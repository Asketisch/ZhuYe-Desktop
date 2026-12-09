#!/usr/bin/env bash
# Git Bash 把 /usr/bin/link.exe（coreutils 硬链接）放到 PATH 最前，rustc 会把它当成 MSVC 链接器。
# setup-windows-target 把本文件设为 BASH_ENV：--noprofile --norc 下仍会加载。
# ZHUYE_MSVC_LINK_DIRS 是 | 分隔的 MSYS 路径，第一项是目标架构目录，之后是宿主链接器目录。

prepend_msvc_link_dir() {
    local dir="$1"
    [ -n "$dir" ] && [ -d "$dir" ] || return 0
    case ":$PATH:" in
        *":$dir:"*)
            PATH=":$PATH:"
            PATH="${PATH//:$dir:/:}"
            PATH="${PATH#:}"
            PATH="${PATH%:}"
            ;;
    esac
    PATH="$dir:$PATH"
}

if [ -n "${ZHUYE_MSVC_LINK_DIRS:-}" ]; then
    IFS='|' read -r -a _zhuye_msvc_link_dirs <<< "$ZHUYE_MSVC_LINK_DIRS" || true
    _zhuye_i=${#_zhuye_msvc_link_dirs[@]}
    while [ "$_zhuye_i" -gt 0 ]; do
        _zhuye_i=$((_zhuye_i - 1))
        prepend_msvc_link_dir "${_zhuye_msvc_link_dirs[$_zhuye_i]}"
    done
    unset _zhuye_msvc_link_dirs _zhuye_i
fi
unset -f prepend_msvc_link_dir
export PATH
