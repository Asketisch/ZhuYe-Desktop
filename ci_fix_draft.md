# ci.yml ssh e2e job 修复草稿（待 R5 探针绿灯后套用）

## 1. setup 步骤（Install upstream ZhuYe CLI & configure loopback OpenSSH Server）

在 `Add-LocalGroupMember -Group 'Users' -Member $ciUser -ErrorAction SilentlyContinue` 之后追加：

```powershell
          # Windows Server 2025 runner 镜像 sshd 密码路径存在机器级缺陷：凭据校验
          # 登录(4624)成功后紧跟一次空用户名 type 8 LSA 登录失败(4625 NOUSER /
          # 0xc0000064)，SSH 层恒报 Permission denied（3 账户 × 双客户端复现，
          # passwordreq:yes / net user 建户 / 换客户端均无效）。CI 改走产品原生
          # 密钥登录链路（has_password=false → ssh BatchMode）：密钥装入 ssh-agent，
          # zhuye_ci authorized_keys 按严格 ACL 安装。
          Set-Service ssh-agent -StartupType Manual
          Start-Service ssh-agent
          $sshKey = 'C:\zhuye-ci-key'
          & ssh-keygen -q -t ed25519 -N '' -f $sshKey
          & ssh-add $sshKey
          $authDir = "C:\Users\$ciUser\.ssh"
          New-Item -ItemType Directory -Force -Path $authDir | Out-Null
          $authKeys = Join-Path $authDir 'authorized_keys'
          Set-Content -Path $authKeys -Value ((Get-Content "$sshKey.pub" -Raw).Trim())
          # 先锁文件后锁目录：目录收紧后 admin 仍保留显式授权
          icacls $authKeys /inheritance:r /grant "${ciUser}:F" /grant 'SYSTEM:F' /grant "${env:USERNAME}:F"
          icacls $authDir /inheritance:r /grant "${ciUser}:(OI)(CI)F" /grant 'SYSTEM:F' /grant "${env:USERNAME}:F"
```

## 2. 验收步骤（Run Windows OpenSSH acceptance ...）

env 增加：
```yaml
          SSH_AUTH_SOCK: '\\.\pipe\openssh-ssh-agent'
```

python 命令改：
```
            --password '' `        # 无密码 = ssh BatchMode 密钥登录（见 setup 注释）
```

## 3. 步骤名与注释同步
- setup 步骤注释补充方案说明（中文）
- job 步骤名保持不变（known_hosts + askpass 措辞可微调为 known_hosts + 密钥/BatchMode）
