<#
.SYNOPSIS
    烛夜（ZhuYe）Windows 打包编译环境一键安装脚本。

.DESCRIPTION
    幂等安装 scripts/build.sh 在 Windows 打包所需的全部工具链（已安装的自动跳过）：
      - Git for Windows（提供打包脚本依赖的 Git Bash）
      - rustup 与 Rust stable MSVC 工具链（默认 host 改为 MSVC，含 rustfmt / clippy）
      - Visual Studio 2022 生成工具（C++ 桌面开发：MSVC 编译器、链接器与 Windows SDK）
      - LLVM（clang / clang-cl，仅 ARM64 宿主编译 ring / aws-lc-sys 依赖）
      - CMake 与 Ninja（编译 CEF C++ wrapper）
      - Inno Setup 6（生成 setup 安装向导，scripts/build.sh 默认打包目标）
      - WiX Toolset（优先复用已装 WiX v3，缺省安装 WiX v5 CLI 用于 .msi；可用 -SkipMsi 跳过）
      - Python Pillow（图标检查/生成脚本依赖）
    不会修改仓库内任何文件。请在普通（非管理员）终端运行：winget 会在需要时自行触发 UAC；
    若当前已是管理员终端，便携包（CMake / Ninja）会自动改用 --scope machine 安装。

.PARAMETER DryRun
    只打印将执行的动作并展示当前环境状态，不实际安装。

.PARAMETER SkipMsi
    跳过 WiX CLI 安装（只打 setup 安装包时可跳过）。

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File scripts\setup-windows-build-env.ps1

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File scripts\setup-windows-build-env.ps1 -DryRun
#>

[CmdletBinding()]
param(
    [switch]$DryRun,
    [switch]$SkipMsi
)

$ErrorActionPreference = 'Stop'
$script:Failures = New-Object System.Collections.Generic.List[string]
$script:WingetPath = $null
$script:NeedsDotnetRollForward = $false
$script:RepoRoot = Split-Path -Parent $PSScriptRoot
# 发布目标固定为 MSVC；ARM64 宿主机器用原生 aarch64 三元组。
$script:HostTriple = 'x86_64-pc-windows-msvc'
if ($env:PROCESSOR_ARCHITECTURE -and $env:PROCESSOR_ARCHITECTURE.ToUpperInvariant() -eq 'ARM64') {
    $script:HostTriple = 'aarch64-pc-windows-msvc'
}

# ── 输出与失败记录 ──────────────────────────────────────────────────

function Write-Step { param([string]$Message) Write-Host ''; Write-Host "==> $Message" -ForegroundColor Cyan }
function Write-Ok   { param([string]$Message) Write-Host "    [OK] $Message" -ForegroundColor Green }
function Write-Skip { param([string]$Message) Write-Host "    [跳过] $Message" -ForegroundColor DarkGray }
function Write-Warn { param([string]$Message) Write-Host "    [注意] $Message" -ForegroundColor Yellow }
function Write-Fail { param([string]$Message) Write-Host "    [失败] $Message" -ForegroundColor Red }

# 记录失败但继续执行后续步骤，最后统一汇总；任何失败都会让脚本以非零退出码结束。
function Add-Failure {
    param([string]$Message)
    Write-Fail $Message
    $script:Failures.Add($Message)
}

function Test-IsAdministrator {
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $principal = New-Object Security.Principal.WindowsPrincipal($identity)
    return $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}

# ── 通用环境辅助 ────────────────────────────────────────────────────

# 将注册表（Machine/User）中的新 PATH 合并进当前会话，避免 winget 装完后本会话找不到命令。
function Update-SessionPath {
    $seen = New-Object System.Collections.Generic.HashSet[string]
    $merged = New-Object System.Collections.Generic.List[string]
    $sources = @()
    foreach ($scope in @('Machine', 'User')) {
        $value = [Environment]::GetEnvironmentVariable('Path', $scope)
        if ($value) { $sources += ($value -split ';') }
    }
    $sources += ($env:Path -split ';')
    foreach ($entry in $sources) {
        if (-not $entry) { continue }
        if ($seen.Add($entry.ToLowerInvariant())) { $merged.Add($entry) }
    }
    $env:Path = $merged -join ';'
}

# 幂等把目录追加到用户级 PATH（dotnet tool 的全局工具目录默认不一定在 PATH 中）。
function Add-UserPathEntry {
    param([Parameter(Mandatory = $true)][string]$Dir)
    $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
    $entries = @()
    if ($userPath) { $entries = @($userPath -split ';' | Where-Object { $_ }) }
    $normalized = $Dir.TrimEnd('\').ToLowerInvariant()
    foreach ($entry in $entries) {
        if ($entry.TrimEnd('\').ToLowerInvariant() -eq $normalized) { return }
    }
    $newValue = $Dir
    if ($entries.Count -gt 0) { $newValue = ($entries -join ';') + ';' + $Dir }
    [Environment]::SetEnvironmentVariable('Path', $newValue, 'User')
}

function Find-Winget {
    if ($script:WingetPath) { return $script:WingetPath }
    $cmd = Get-Command winget.exe -ErrorAction SilentlyContinue
    if ($cmd) { $script:WingetPath = $cmd.Source; return $script:WingetPath }
    $candidates = @()
    if ($env:LOCALAPPDATA) { $candidates += (Join-Path $env:LOCALAPPDATA 'Microsoft\WindowsApps\winget.exe') }
    if ($env:ProgramFiles) { $candidates += (Join-Path $env:ProgramFiles 'WindowsApps\winget.exe') }
    foreach ($cand in $candidates) {
        if (Test-Path -LiteralPath $cand) { $script:WingetPath = $cand; return $script:WingetPath }
    }
    return $null
}

# 通用 winget 安装：dry-run 只打印计划；真实安装后调用方再按各工具专属探针校验。
# winget 拒绝在管理员上下文安装用户级便携包（0x8A15007D），故管理员终端下对便携包改用 --scope machine。
function Invoke-WingetInstall {
    param(
        [Parameter(Mandatory = $true)][string]$Id,
        [Parameter(Mandatory = $true)][string]$Name,
        [string]$Override,
        [switch]$Portable
    )
    $winget = Find-Winget
    if (-not $winget) {
        Add-Failure "$Name：未找到 winget（Microsoft Store 的『应用安装程序』），无法自动安装"
        return $false
    }
    $scope = @()
    if ($Portable -and (Test-IsAdministrator)) { $scope = @('--scope', 'machine') }
    Write-Step "安装 $Name（winget id: $Id）"
    if ($DryRun) {
        $scopeHint = if ($scope.Count -gt 0) { ' ' + ($scope -join ' ') } else { '' }
        Write-Warn "dry-run：将执行 winget install --id $Id --exact --source winget$scopeHint"
        return $false
    }
    $wingetArgs = @(
        'install', '--id', $Id, '--exact', '--source', 'winget',
        '--accept-package-agreements', '--accept-source-agreements', '--disable-interactivity'
    )
    if ($Override) { $wingetArgs += @('--override', $Override) }
    if ($scope.Count -gt 0) { $wingetArgs += $scope }
    & $winget @wingetArgs
    $code = $LASTEXITCODE
    if ($code -ne 0) { Write-Warn "winget install $Id 返回非零退出码 $code（继续校验是否已安装成功）" }
    Update-SessionPath
    return $true
}

# ── 各工具探针 ──────────────────────────────────────────────────────

function Test-GitBash {
    $candidates = @(
        'C:\Program Files\Git\bin\bash.exe',
        'C:\Program Files (x86)\Git\bin\bash.exe'
    )
    $git = Get-Command git.exe -ErrorAction SilentlyContinue
    if ($git) {
        $root = Split-Path (Split-Path $git.Source -Parent) -Parent
        $candidates += (Join-Path $root 'bin\bash.exe')
    }
    foreach ($cand in $candidates) {
        if ($cand -and (Test-Path -LiteralPath $cand)) { return $true }
    }
    return $false
}

function Get-VsWherePath {
    $candidates = @()
    if (${env:ProgramFiles(x86)}) {
        $candidates += (Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe')
    }
    if ($env:ProgramFiles) {
        $candidates += (Join-Path $env:ProgramFiles 'Microsoft Visual Studio\Installer\vswhere.exe')
    }
    foreach ($cand in $candidates) {
        if (Test-Path -LiteralPath $cand) { return $cand }
    }
    return $null
}

function Get-VsComponentId {
    if ($script:HostTriple -eq 'aarch64-pc-windows-msvc') {
        return 'Microsoft.VisualStudio.Component.VC.Tools.ARM64'
    }
    return 'Microsoft.VisualStudio.Component.VC.Tools.x86.x64'
}

function Get-VsInstallPath {
    $vswhere = Get-VsWherePath
    if (-not $vswhere) { return $null }
    $previous = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try {
        $path = @(& $vswhere -products '*' -latest -requires (Get-VsComponentId) -property installationPath 2>$null)
    } finally {
        $ErrorActionPreference = $previous
    }
    $resolved = ($path -join '').Trim()
    if ($resolved) { return $resolved }
    return $null
}

function Test-VsBuildTools {
    return [bool](Get-VsInstallPath)
}

function Find-LlvmBin {
    $clang = Get-Command clang.exe -ErrorAction SilentlyContinue
    $clangCl = Get-Command clang-cl.exe -ErrorAction SilentlyContinue
    if ($clang -and $clangCl) {
        return @{ Dir = (Split-Path $clang.Source -Parent); OnPath = $true }
    }
    $candidates = @()
    $vsInstall = Get-VsInstallPath
    if ($vsInstall) {
        $candidates += (Join-Path $vsInstall 'VC\Tools\Llvm\ARM64\bin')
        $candidates += (Join-Path $vsInstall 'VC\Tools\Llvm\x64\bin')
    }
    $candidates += @(
        'C:\Program Files\LLVM\bin',
        'C:\Program Files (Arm)\LLVM\bin'
    )
    if ($env:ProgramFiles) {
        $candidates += (Join-Path $env:ProgramFiles 'LLVM\bin')
    }
    foreach ($dir in ($candidates | Select-Object -Unique)) {
        if ($dir -and (Test-Path -LiteralPath (Join-Path $dir 'clang.exe')) -and (Test-Path -LiteralPath (Join-Path $dir 'clang-cl.exe'))) {
            return @{ Dir = $dir; OnPath = $false }
        }
    }
    return $null
}

# 仓库内 rustc 实际使用的工具链必须是 MSVC（rust-toolchain.toml 的 channel = "stable" 按 rustup 默认 host 解析），
# 且已安装 rustfmt / clippy 组件。
function Test-MsvcToolchain {
    if (-not (Get-Command rustup.exe -ErrorAction SilentlyContinue)) { return $false }
    $expected = 'stable-' + $script:HostTriple
    $previous = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try {
        $list = (@(& rustup toolchain list 2>$null) -join "`n")
        if ($list -notmatch [regex]::Escape($expected)) { return $false }
        $show = (@(& rustup show 2>$null) -join "`n")
        if ($show -notmatch ('Default host:\s*' + [regex]::Escape($script:HostTriple))) { return $false }
        $components = (@(& rustup component list --toolchain $expected --installed 2>$null) -join "`n")
        if ($components -notmatch '(?m)^rustfmt(-|\s|$)') { return $false }
        if ($components -notmatch '(?m)^clippy(-|\s|$)') { return $false }
        Push-Location $script:RepoRoot
        try {
            $rustc = (@(& rustc -vV 2>$null) -join "`n")
        } finally {
            Pop-Location
        }
        return ($rustc -match ('host:\s*' + [regex]::Escape($script:HostTriple)))
    } finally {
        $ErrorActionPreference = $previous
    }
}

function Find-InnoCompiler {
    $cmd = Get-Command ISCC.exe -ErrorAction SilentlyContinue
    if ($cmd) { return $cmd.Source }
    $candidates = @(
        'C:\Program Files (x86)\Inno Setup 6\ISCC.exe',
        'C:\Program Files\Inno Setup 6\ISCC.exe'
    )
    # winget 按用户级安装到 %LOCALAPPDATA%\Programs\Inno Setup 6 且不入 PATH
    if ($env:LOCALAPPDATA) {
        $candidates += (Join-Path $env:LOCALAPPDATA 'Programs\Inno Setup 6\ISCC.exe')
    }
    foreach ($cand in $candidates) {
        if (Test-Path -LiteralPath $cand) { return $cand }
    }
    return $null
}

function Find-WixV3 {
    $candle = Get-Command candle.exe -ErrorAction SilentlyContinue
    $light = Get-Command light.exe -ErrorAction SilentlyContinue
    if (-not $candle) { $candle = Get-Command candle -ErrorAction SilentlyContinue }
    if (-not $light) { $light = Get-Command light -ErrorAction SilentlyContinue }
    if ($candle -and $light) {
        return @{ Kind = 'v3'; Path = $candle.Source; Dir = (Split-Path $candle.Source -Parent); OnPath = $true }
    }
    $dirs = @()
    if ($env:WIX) { $dirs += (Join-Path $env:WIX 'bin') }
    foreach ($pf in @('C:\Program Files (x86)', 'C:\Program Files')) {
        if (-not (Test-Path -LiteralPath $pf)) { continue }
        $dirs += @(Get-ChildItem -Path $pf -Directory -Filter 'WiX Toolset*' -ErrorAction SilentlyContinue |
            ForEach-Object { Join-Path $_.FullName 'bin' })
    }
    foreach ($dir in ($dirs | Select-Object -Unique)) {
        if ($dir -and (Test-Path -LiteralPath (Join-Path $dir 'candle.exe')) -and (Test-Path -LiteralPath (Join-Path $dir 'light.exe'))) {
            return @{ Kind = 'v3'; Path = (Join-Path $dir 'candle.exe'); Dir = $dir; OnPath = $false }
        }
    }
    return $null
}

function Find-Wix {
    $v3 = Find-WixV3
    if ($v3) { return $v3 }
    $cmd = Get-Command wix.exe -ErrorAction SilentlyContinue
    if (-not $cmd) { $cmd = Get-Command wix -ErrorAction SilentlyContinue }
    if ($cmd) {
        return @{ Kind = 'v4'; Path = $cmd.Source; Dir = (Split-Path $cmd.Source -Parent); OnPath = $true }
    }
    if ($env:USERPROFILE) {
        $tool = Join-Path $env:USERPROFILE '.dotnet\tools\wix.exe'
        if (Test-Path -LiteralPath $tool) {
            return @{ Kind = 'v4'; Path = $tool; Dir = (Split-Path $tool -Parent); OnPath = $false }
        }
    }
    return $null
}

# 探测 wix CLI 在当前环境中是否需要 DOTNET_ROLL_FORWARD=Major（仅安装 .NET 9+ 时需要）。
function Test-WixCliNeedsRollForward {
    param([Parameter(Mandatory = $true)][string]$WixPath)
    $previous = $ErrorActionPreference
    $previousRollForward = $env:DOTNET_ROLL_FORWARD
    $ErrorActionPreference = 'Continue'
    try {
        Remove-Item Env:DOTNET_ROLL_FORWARD -ErrorAction SilentlyContinue
        $null = & $WixPath --version 2>$null
        if ($LASTEXITCODE -eq 0) { return $false }
        $env:DOTNET_ROLL_FORWARD = 'Major'
        $null = & $WixPath --version 2>$null
        if ($LASTEXITCODE -eq 0) { return $true }
        return $false
    } finally {
        if ($null -eq $previousRollForward) { Remove-Item Env:DOTNET_ROLL_FORWARD -ErrorAction SilentlyContinue }
        else { $env:DOTNET_ROLL_FORWARD = $previousRollForward }
        $ErrorActionPreference = $previous
    }
}

function Invoke-Python {
    param(
        [Parameter(Mandatory = $true)][hashtable]$Interpreter,
        [Parameter(Mandatory = $true)][string[]]$Arguments
    )
    $all = @($Interpreter.Prefix) + $Arguments
    $previous = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try {
        $output = & $Interpreter.Exe @all 2>&1
        $code = $LASTEXITCODE
    } finally {
        $ErrorActionPreference = $previous
    }
    return @{ Code = $code; Output = (@($output) -join "`n") }
}

# 返回可用的 Python 解释器（含 py -3 兜底）；排除执行会弹商店的 WindowsApps 占位别名。
function Get-PythonCommand {
    foreach ($name in @('python.exe', 'python3.exe')) {
        $cmd = Get-Command $name -ErrorAction SilentlyContinue
        if (-not $cmd) { continue }
        $interpreter = @{ Exe = $cmd.Source; Prefix = @() }
        $result = Invoke-Python -Interpreter $interpreter -Arguments @('--version')
        if ($result.Code -eq 0 -and $result.Output -match 'Python 3') { return $interpreter }
    }
    $py = Get-Command py.exe -ErrorAction SilentlyContinue
    if ($py) {
        $interpreter = @{ Exe = $py.Source; Prefix = @('-3') }
        $result = Invoke-Python -Interpreter $interpreter -Arguments @('--version')
        if ($result.Code -eq 0) { return $interpreter }
    }
    return $null
}

function Test-Pillow {
    $py = Get-PythonCommand
    if (-not $py) { return $false }
    $result = Invoke-Python -Interpreter $py -Arguments @('-c', 'import PIL')
    return ($result.Code -eq 0)
}

# ── 各工具安装步骤 ──────────────────────────────────────────────────

function Ensure-Git {
    if (Test-GitBash) { Write-Skip 'Git for Windows 已安装（Git Bash 可用）'; return }
    if (-not (Invoke-WingetInstall -Id 'Git.Git' -Name 'Git for Windows')) { return }
    if (Test-GitBash) { Write-Ok 'Git for Windows 安装完成' }
    else { Add-Failure 'Git for Windows：安装后未找到 Git Bash（请重开终端后再运行本脚本）' }
}

function Ensure-Rust {
    if (Test-MsvcToolchain) {
        Write-Skip "Rust $($script:HostTriple) 工具链已就绪（含 rustfmt / clippy）"
        return
    }
    if (-not (Get-Command rustup.exe -ErrorAction SilentlyContinue)) {
        if (-not (Invoke-WingetInstall -Id 'Rustlang.Rustup' -Name 'rustup（Rust 工具链管理器）')) { return }
        if (-not (Get-Command rustup.exe -ErrorAction SilentlyContinue)) {
            Add-Failure 'rustup：安装后仍找不到 rustup.exe（请重开终端后再运行本脚本）'
            return
        }
        Write-Ok 'rustup 安装完成'
    } else {
        Write-Skip 'rustup 已安装'
    }

    $expected = 'stable-' + $script:HostTriple
    Write-Step "将 rustup 默认 host 设为 $($script:HostTriple)（保证仓库 rust-toolchain.toml 解析到 MSVC）"
    if ($DryRun) {
        Write-Warn "dry-run：将执行 rustup set default-host $($script:HostTriple)"
        Write-Warn "dry-run：将执行 rustup toolchain install $expected --profile minimal --component rustfmt --component clippy"
        Write-Warn "dry-run：将执行 rustup default $expected"
        return
    }
    & rustup set default-host $script:HostTriple
    if ($LASTEXITCODE -ne 0) { Add-Failure "rustup set default-host 失败（exit=$LASTEXITCODE）"; return }

    Write-Step "安装 Rust $expected 工具链（含 rustfmt / clippy）"
    & rustup toolchain install $expected --profile minimal --component rustfmt --component clippy
    if ($LASTEXITCODE -ne 0) { Add-Failure "rustup 工具链安装失败（exit=$LASTEXITCODE）"; return }

    Write-Step "将默认 Rust 工具链切换为 $expected"
    & rustup default $expected
    if ($LASTEXITCODE -ne 0) { Add-Failure "rustup default 切换失败（exit=$LASTEXITCODE）"; return }
    Write-Ok 'Rust MSVC 工具链就绪'
}

function Ensure-LlvmClang {
    if ($script:HostTriple -ne 'aarch64-pc-windows-msvc') { return }
    $llvm = Find-LlvmBin
    if ($llvm) {
        if ($llvm.OnPath) {
            Write-Skip 'LLVM（clang / clang-cl）已安装'
        } elseif ($DryRun) {
            Write-Warn "dry-run：检测到 LLVM（$($llvm.Dir)），将加入用户级 PATH"
        } else {
            Add-UserPathEntry -Dir $llvm.Dir
            Update-SessionPath
            Write-Ok "LLVM（clang / clang-cl）已就绪，已将 $($llvm.Dir) 加入用户级 PATH"
        }
        return
    }
    if (-not (Invoke-WingetInstall -Id 'LLVM.LLVM' -Name 'LLVM（clang / clang-cl，ARM64 编译依赖）')) { return }
    $llvm = Find-LlvmBin
    if ($llvm) {
        if (-not $llvm.OnPath) {
            Add-UserPathEntry -Dir $llvm.Dir
            Update-SessionPath
        }
        Write-Ok 'LLVM（clang / clang-cl）安装完成'
    } else {
        Add-Failure 'LLVM：安装后未找到 clang.exe / clang-cl.exe（请重开终端后再运行本脚本）'
    }
}

function Ensure-VsBuildTools {
    if (Test-VsBuildTools) { Write-Skip 'Visual Studio 2022 生成工具（MSVC + Windows SDK）已安装'; return }
    $override = '--wait --passive --norestart --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended'
    if (-not (Invoke-WingetInstall -Id 'Microsoft.VisualStudio.2022.BuildTools' -Name 'Visual Studio 2022 生成工具（C++ 桌面开发）' -Override $override)) { return }
    if (Test-VsBuildTools) { Write-Ok 'Visual Studio 2022 生成工具安装完成' }
    else { Add-Failure 'Visual Studio 2022 生成工具：安装后未检测到 MSVC C++ 组件（可能取消或仍在安装）' }
}

function Ensure-CMake {
    if (Get-Command cmake.exe -ErrorAction SilentlyContinue) { Write-Skip 'CMake 已安装'; return }
    if (-not (Invoke-WingetInstall -Id 'Kitware.CMake' -Name 'CMake' -Portable)) { return }
    if (Get-Command cmake.exe -ErrorAction SilentlyContinue) { Write-Ok 'CMake 安装完成' }
    else { Add-Failure 'CMake：安装后当前会话仍找不到 cmake.exe（请重开终端后重新运行本脚本）' }
}

function Ensure-Ninja {
    if (Get-Command ninja.exe -ErrorAction SilentlyContinue) { Write-Skip 'Ninja 已安装'; return }
    if (-not (Invoke-WingetInstall -Id 'Ninja-build.Ninja' -Name 'Ninja' -Portable)) { return }
    if (Get-Command ninja.exe -ErrorAction SilentlyContinue) { Write-Ok 'Ninja 安装完成' }
    else { Add-Failure 'Ninja：安装后当前会话仍找不到 ninja.exe（请重开终端后重新运行本脚本）' }
}

function Ensure-InnoSetup {
    if (Find-InnoCompiler) { Write-Skip 'Inno Setup 6 已安装'; return }
    if (-not (Invoke-WingetInstall -Id 'JRSoftware.InnoSetup' -Name 'Inno Setup 6')) { return }
    if (Find-InnoCompiler) { Write-Ok 'Inno Setup 6 安装完成' }
    else { Add-Failure 'Inno Setup 6：安装后未找到 ISCC.exe' }
}

function Ensure-Wix {
    $existing = Find-Wix
    if ($existing) {
        if ($existing.Kind -eq 'v3') {
            Write-Skip "WiX v3（candle / light）已安装：$($existing.Dir)"
            return
        }
        if (-not $existing.OnPath) {
            if ($DryRun) {
                Write-Warn "dry-run：检测到 WiX CLI（$($existing.Dir)），将加入用户级 PATH"
            } else {
                Add-UserPathEntry -Dir $existing.Dir
                Update-SessionPath
            }
        }
        if (Test-WixCliNeedsRollForward -WixPath $existing.Path) {
            $script:NeedsDotnetRollForward = $true
            Write-Warn '检测到 WiX CLI 依赖 DOTNET_ROLL_FORWARD=Major（当前机器可能仅安装 .NET 9+）'
        }
        Write-Skip 'WiX CLI 已安装'
        return
    }
    if (-not (Get-Command dotnet.exe -ErrorAction SilentlyContinue)) {
        if (-not (Invoke-WingetInstall -Id 'Microsoft.DotNet.SDK.8' -Name '.NET SDK（运行 WiX CLI 依赖）')) { return }
        if (-not (Get-Command dotnet.exe -ErrorAction SilentlyContinue)) {
            Add-Failure '.NET SDK：安装后仍找不到 dotnet.exe（请重开终端后重新运行本脚本）'
            return
        }
    }
    Write-Step '安装 WiX CLI（dotnet tool，版本 5.0.2）'
    if ($DryRun) {
        Write-Warn 'dry-run：将执行 dotnet tool install --global wix --version 5.0.2'
        return
    }
    $previousRollForward = $env:DOTNET_ROLL_FORWARD
    $env:DOTNET_ROLL_FORWARD = 'Major'
    try {
        & dotnet.exe tool install --global wix --version 5.0.2
        $code = $LASTEXITCODE
    } finally {
        if ($null -eq $previousRollForward) { Remove-Item Env:DOTNET_ROLL_FORWARD -ErrorAction SilentlyContinue }
        else { $env:DOTNET_ROLL_FORWARD = $previousRollForward }
    }
    $installed = Find-Wix
    if ($code -ne 0 -and -not $installed) {
        Add-Failure "WiX CLI 安装失败（exit=$code）"
        return
    }
    if ($env:USERPROFILE) {
        $toolsDir = Join-Path $env:USERPROFILE '.dotnet\tools'
        if (Test-Path -LiteralPath $toolsDir) {
            Add-UserPathEntry -Dir $toolsDir
            Update-SessionPath
        }
    }
    $installed = Find-Wix
    if ($installed) {
        if ($installed.Kind -eq 'v4' -and (Test-WixCliNeedsRollForward -WixPath $installed.Path)) {
            $script:NeedsDotnetRollForward = $true
            Write-Warn 'WiX CLI 运行需要 DOTNET_ROLL_FORWARD=Major（将在结尾给出环境变量命令）'
        }
        Write-Ok 'WiX CLI 安装完成'
    } else {
        Add-Failure 'WiX CLI：安装后未找到 wix 命令'
    }
}

function Ensure-Pillow {
    if (Test-Pillow) { Write-Skip 'Python Pillow 已安装'; return }
    $py = Get-PythonCommand
    if (-not $py) {
        if (-not (Invoke-WingetInstall -Id 'Python.Python.3.12' -Name 'Python 3.12（图标脚本依赖）')) { return }
        $py = Get-PythonCommand
        if (-not $py) { Add-Failure 'Python：安装后仍找不到可用的 python（请重开终端后重新运行本脚本）'; return }
    }
    Write-Step '安装 Python Pillow（图标检查/生成依赖）'
    if ($DryRun) {
        Write-Warn 'dry-run：将执行 python -m pip install pillow'
        return
    }
    $result = Invoke-Python -Interpreter $py -Arguments @('-m', 'pip', 'install', '--disable-pip-version-check', 'pillow')
    if ($result.Code -ne 0 -and -not (Test-Pillow)) {
        Add-Failure "Pillow 安装失败（exit=$($result.Code)）；可手动执行：python -m pip install pillow"
        return
    }
    if (Test-Pillow) { Write-Ok 'Pillow 安装完成' }
    else { Add-Failure 'Pillow：安装后仍无法 python -c "import PIL"' }
}

function Show-Summary {
    $title = if ($DryRun) { '当前环境状态（dry-run，未执行安装）' } else { '安装结果汇总' }
    Write-Step $title
    $items = @(
        @{ Name = 'Git Bash'; Ok = (Test-GitBash) },
        @{ Name = 'Rust MSVC 工具链'; Ok = (Test-MsvcToolchain) },
        @{ Name = 'VS 2022 生成工具（MSVC + Windows SDK）'; Ok = (Test-VsBuildTools) },
        @{ Name = 'CMake'; Ok = [bool](Get-Command cmake.exe -ErrorAction SilentlyContinue) },
        @{ Name = 'Ninja'; Ok = [bool](Get-Command ninja.exe -ErrorAction SilentlyContinue) },
        @{ Name = 'Inno Setup 6'; Ok = [bool](Find-InnoCompiler) },
        @{ Name = 'Python Pillow'; Ok = (Test-Pillow) }
    )
    if ($script:HostTriple -eq 'aarch64-pc-windows-msvc') {
        $items += @{ Name = 'LLVM（clang / clang-cl）'; Ok = [bool](Find-LlvmBin) }
    }
    if (-not $SkipMsi) { $items += @{ Name = 'WiX Toolset（v3 / v5）'; Ok = [bool](Find-Wix) } }
    foreach ($item in $items) {
        if ($item.Ok) { Write-Ok $item.Name } else { Write-Warn ("{0}：未就绪" -f $item.Name) }
    }
}

# ── 主流程 ──────────────────────────────────────────────────────────

Write-Host ''
Write-Host '烛夜（ZhuYe）Windows 打包编译环境安装' -ForegroundColor Cyan
Write-Host ("模式：{0} | 跳过 WiX：{1} | 管理员：{2} | 目标三元组：{3}" -f `
    $(if ($DryRun) { 'dry-run' } else { '安装' }), $SkipMsi, (Test-IsAdministrator), $script:HostTriple)

Ensure-Git
Ensure-Rust
Ensure-VsBuildTools
Ensure-LlvmClang
Ensure-CMake
Ensure-Ninja
Ensure-InnoSetup
if ($SkipMsi) { Write-Skip '已按 -SkipMsi 跳过 WiX Toolset' } else { Ensure-Wix }
Ensure-Pillow
Show-Summary

$exitCode = 0
if ($script:Failures.Count -gt 0) {
    Write-Host ''
    Write-Host ("共 {0} 项安装失败：" -f $script:Failures.Count) -ForegroundColor Red
    foreach ($failure in $script:Failures) { Write-Host "  - $failure" -ForegroundColor Red }
    $exitCode = 1
} elseif (-not $DryRun) {
    $isArm64 = ($script:HostTriple -eq 'aarch64-pc-windows-msvc')
    $nativeToolsName = if ($isArm64) { 'ARM64 Native Tools Command Prompt for VS 2022' } else { 'x64 Native Tools Command Prompt for VS 2022' }
    $msvcLinkSubdir = if ($isArm64) { 'bin/HostARM64/arm64' } else { 'bin/Hostx64/x64' }
    $bundlesArg = if ($SkipMsi) { 'setup' } else { 'setup,msi' }
    Write-Host ''
    Write-Host '全部组件已就绪。下一步打包：' -ForegroundColor Green
    Write-Host ("  1. 重开终端，打开「{0}」，cd 到仓库目录" -f $nativeToolsName)
    Write-Host '  2. 启动 Git Bash："C:\Program Files\Git\bin\bash.exe"'
    Write-Host '  3. 在 Git Bash 中执行（避免 Git Bash 自带 link.exe 抢先于 MSVC 链接器）：'
    Write-Host ("       export ZHUYE_MSVC_LINK_DIRS=`"`$(cygpath -u `"`$VCToolsInstallDir`"){0}`"" -f $msvcLinkSubdir)
    Write-Host '       export BASH_ENV="$PWD/.github/actions/setup-windows-target/msvc-bash-env.sh"'
    if ($script:NeedsDotnetRollForward) {
        Write-Host '       export DOTNET_ROLL_FORWARD=Major'
    }
    Write-Host ("  4. 打包：bash scripts/build.sh --bundles={0}（首次会自动下载 CEF 158 SDK 到 %LOCALAPPDATA%\zhuye-cef）" -f $bundlesArg)
}
exit $exitCode
