# 各场景共用启动、超时、隔离和报告逻辑。调用方先加载 tests/lib.sh。
execute_window_scenario() {
    local name="$1" result="$2" seconds="$3"
    RUN_TIMEOUT_GRACE=5 run_with_timeout "$seconds" env RESULT_DIR="$result" E2E_SCENARIO="$name" \
        E2E_SCENARIOS="$name" E2E_SKIP_VISUAL=1 bash "$HERE/run.sh"
}

record_window_result() {
    local scenario="$1" case_dir="$2" rc="$3" timeout="$4"
    local name="窗口场景: $scenario" raw="$case_dir/e2e-window-cases.raw" reason=""
    [ "${PLATFORM:-}" != Darwin ] || raw="$case_dir/e2e-macos-scenarios.raw"
    if [ "$rc" -eq 124 ]; then
        reason="超过单场景时限 ${timeout}s"
    elif [ ! -s "$raw" ] || ! awk -F '\t' -v name="$name" \
        'NR != 1 || $2 != name || $1 !~ /^(PASS|FAIL|SKIP)$/ {bad=1} END {exit bad || NR != 1}' "$raw"; then
        reason="未收到本场景的唯一结果，退出码 $rc"
    elif [ "$rc" -ne 0 ] && ! grep -q '^FAIL' "$raw"; then
        reason="场景进程异常退出 $rc"
    fi
    if [ -n "$reason" ]; then
        printf 'FAIL\t%s\t%s\n' "$name" "$reason" > "$case_dir/result.raw"
    else
        cp "$raw" "$case_dir/result.raw" || return 1
    fi
    suite_absorb "$case_dir/result.raw"
    if grep -q '^FAIL' "$case_dir/result.raw"; then
        echo "         │ 诊断目录: $case_dir"
        tail -12 "$case_dir/runner.log" | sed 's/^/         │ /'
    fi
}

run_window_scenarios() {
    local selected="${E2E_SCENARIOS:-}" timeout="${E2E_SCENARIO_TIMEOUT:-900}"
    local subdir=e2e-scenarios selection_var=E2E_SCENARIOS scenario requested case_dir rc
    local -a scenarios=()
    if [ "${E2E_LIVE_MODE:-0}" = 1 ]; then
        scenarios=(live-chat live-session)
        subdir=live-window
        selection_var=E2E_LIVE_SCENARIOS
        selected="${E2E_LIVE_SCENARIOS:-live-chat}"
    else
        while IFS= read -r scenario || [ -n "$scenario" ]; do
            [ -z "$scenario" ] || scenarios+=("$scenario")
        done < "$HERE/scenario-names.txt"
    fi
    if [ "${#scenarios[@]}" -eq 0 ] || ! [[ "$timeout" =~ ^[1-9][0-9]*$ ]]; then
        tcase "窗口场景配置有效" false
        return 1
    fi
    # 先校验全部名称，防止拼写错误导致只执行部分选择。
    for requested in $selected; do
        case " ${scenarios[*]} " in *" $requested "*) ;; *)
            tcase "未知窗口场景($requested)" false
            return 1 ;;
        esac
    done
    for scenario in "${scenarios[@]}"; do
        if [ -n "$selected" ]; then
            case " $selected " in *" $scenario "*) ;; *)
                tskip "窗口场景: $scenario" "未被 $selection_var 选择"
                continue ;;
            esac
        fi
        case_dir="$RESULT_DIR/$subdir/$scenario"
        mkdir -p "$case_dir" || { tcase "创建场景目录($scenario)" false; return 1; }
        case_dir="$(cd "$case_dir" && pwd)" || return 1
        # 清除本套件上次生成的诊断，保留同目录里的其它文件。
        rm -f "$case_dir"/e2e-* "$case_dir"/macos-*.{log,json} "$case_dir"/window-*.png "$case_dir/result.raw"
        echo "  场景: $scenario"
        rc=0
        execute_window_scenario "$scenario" "$case_dir" "$timeout" > "$case_dir/runner.log" 2>&1 || rc=$?
        if [ "${E2E_KEEP:-0}" = 1 ]; then
            grep -F '保留隔离现场:' "$case_dir/runner.log" || true
        fi
        record_window_result "$scenario" "$case_dir" "$rc" "$timeout" || { tcase "读取场景结果($scenario)" false; return 1; }
    done
    return 0
}
