# Git Bash 的脚本路径与 Windows 原生进程的路径使用不同格式。
configure_windows_isolation() {
    local native_home
    mkdir -p "$ISO_HOME/AppData/Roaming" "$ISO_HOME/AppData/Local" || return 1
    native_home=$(cygpath -am "$ISO_HOME") || return 1
    export USERPROFILE="$native_home"
    export APPDATA="$native_home/AppData/Roaming"
    export LOCALAPPDATA="$native_home/AppData/Local"
    export ZHUYE_HOME="$native_home/.zhuye"
    export WEBVIEW2_USER_DATA_FOLDER="$LOCALAPPDATA/WebView2"
    export TEMP="$native_home/tmp" TMP="$native_home/tmp"
}

windows_shell_path() {
    cygpath -au -- "$1"
}
