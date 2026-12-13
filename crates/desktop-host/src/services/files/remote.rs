//! SSH 远程工作区文件浏览、检索与读写代理实现（与本地 `services::{files, search}` 同构返回）。

use std::time::Duration;

use crate::error::{HostError, HostResult};
use crate::services::agent::{base64_decode, base64_encode};
use crate::services::files::{
    DirEntry, DirListing, FILE_READ_MAX, FileReadResult, decode_file_content, should_skip,
};
use crate::services::search::{FileSearchHit, FileSearchResult, SearchRank};
use crate::state::remote::RemoteHost;
use crate::state::remote::transport::sh_quote;
use crate::state::remote::workspace_proxy::{remote_target_guard_script, run_remote_ws_cmd};

const REMOTE_WS_TIMEOUT: Duration = Duration::from_secs(20);

/// 解析远端 `find` 树并按与本地 `walk_dir` 同口径的「目录优先、名称不区分大小写」层级排序。
pub(super) fn parse_remote_dir_listing(root: &str, stdout: &str, cap: usize) -> DirListing {
    let mut entries: Vec<DirEntry> = Vec::new();
    let mut truncated = false;
    let prefix = if root.ends_with('/') {
        root.to_string()
    } else {
        format!("{root}/")
    };
    for line in stdout.lines() {
        let parts: Vec<&str> = line.splitn(4, '\t').collect();
        if parts.len() < 4 {
            continue;
        }
        let kind = parts[0].trim();
        let size: u64 = parts[1].trim().parse().unwrap_or(0);
        let mtime: i64 = parts[2].trim().parse().unwrap_or(0);
        let rel = parts[3].trim().trim_start_matches("./");
        if rel.is_empty() || rel == "." {
            continue;
        }
        if rel.split('/').any(should_skip) {
            continue;
        }
        if entries.len() >= cap {
            truncated = true;
            break;
        }
        let depth = rel.matches('/').count();
        let name = rel.rsplit('/').next().unwrap_or(rel).to_string();
        entries.push(DirEntry {
            name,
            path: format!("{prefix}{rel}"),
            kind: kind.to_string(),
            size,
            mtime,
            depth,
        });
    }
    entries.sort_by(|a, b| {
        a.depth
            .cmp(&b.depth)
            .then_with(|| {
                let da = u8::from(a.kind != "dir");
                let db = u8::from(b.kind != "dir");
                da.cmp(&db)
            })
            .then_with(|| {
                a.name
                    .to_ascii_lowercase()
                    .cmp(&b.name.to_ascii_lowercase())
            })
    });
    DirListing {
        root: root.to_string(),
        entries,
        truncated,
    }
}

/// 列出 SSH 远端工作区目录树。
pub(crate) async fn remote_list_dir(
    host: &RemoteHost,
    password: Option<&str>,
    cwd: &str,
    path: Option<&str>,
    max_depth: Option<usize>,
) -> HostResult<DirListing> {
    let guard = remote_target_guard_script(cwd, path, false).map_err(|msg| HostError { msg })?;
    let depth = max_depth.unwrap_or(4).clamp(1, 12);
    let script = format!(
        "{guard}\n\
         [ -d \"$target\" ] || {{ echo \"not a directory: $target\" >&2; exit 44; }}\n\
         printf '__ROOT__\\t%s\\n' \"$target\"\n\
         cd -- \"$target\" || exit 44\n\
         find . -mindepth 1 -maxdepth {depth} \\\n\
           \\( -name '.*' -o -name node_modules -o -name target -o -name dist -o -name build -o -name __pycache__ -o -name venv \\) -prune -o -print | head -n 2050 | while IFS= read -r p; do\n\
           [ -n \"$p\" ] || continue\n\
           if [ -L \"$p\" ]; then k=symlink; sz=0; mt=0;\n\
           elif [ -d \"$p\" ]; then k=dir; sz=0; mt=$(stat -c '%Y' \"$p\" 2>/dev/null || stat -f '%m' \"$p\" 2>/dev/null || echo 0);\n\
           else k=file; sz=$(stat -c '%s' \"$p\" 2>/dev/null || stat -f '%z' \"$p\" 2>/dev/null || wc -c < \"$p\" 2>/dev/null | tr -d ' '); mt=$(stat -c '%Y' \"$p\" 2>/dev/null || stat -f '%m' \"$p\" 2>/dev/null || echo 0); fi\n\
           printf '%s\\t%s\\t%s\\t%s\\n' \"$k\" \"${{sz:-0}}\" \"${{mt:-0}}\" \"$p\"\n\
         done"
    );
    let out = run_remote_ws_cmd(host, password, &script, None, REMOTE_WS_TIMEOUT)
        .await
        .map_err(HostError::from)?;
    if !out.success {
        return Err(HostError {
            msg: String::from_utf8_lossy(&out.stderr).trim().to_string(),
        });
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut lines = text.lines();
    let root = lines
        .next()
        .and_then(|l| l.strip_prefix("__ROOT__\t"))
        .unwrap_or(cwd)
        .to_string();
    let body: String = lines.collect::<Vec<_>>().join("\n");
    Ok(parse_remote_dir_listing(&root, &body, 2_000))
}

/// 读取 SSH 远端工作区文件内容（上限 1 MiB + Base64 传输保证二进制零破坏）。
pub(crate) async fn remote_read_file(
    host: &RemoteHost,
    password: Option<&str>,
    cwd: &str,
    path: &str,
) -> HostResult<FileReadResult> {
    let guard =
        remote_target_guard_script(cwd, Some(path), false).map_err(|msg| HostError { msg })?;
    let max_read = FILE_READ_MAX + 1;
    let script = format!(
        "{guard}\n\
         [ -f \"$target\" ] || {{ echo \"not a file: $target\" >&2; exit 44; }}\n\
         sz=$(wc -c < \"$target\" | tr -d ' ')\n\
         printf '__HDR__\\t%s\\t%s\\n' \"${{sz:-0}}\" \"$target\"\n\
         head -c {max_read} \"$target\" | base64 | tr -d '\\r\\n'"
    );
    let out = run_remote_ws_cmd(host, password, &script, None, REMOTE_WS_TIMEOUT)
        .await
        .map_err(HostError::from)?;
    if !out.success {
        return Err(HostError {
            msg: String::from_utf8_lossy(&out.stderr).trim().to_string(),
        });
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let mut lines = stdout.lines();
    let hdr = lines.next().unwrap_or("");
    let (size, target_path) = if let Some(rest) = hdr.strip_prefix("__HDR__\t") {
        let mut p = rest.splitn(2, '\t');
        let s: u64 = p.next().and_then(|v| v.parse().ok()).unwrap_or(0);
        let t = p.next().unwrap_or(path).to_string();
        (s, t)
    } else {
        (0, path.to_string())
    };
    let b64: String = lines.collect();
    let mut bytes = base64_decode(&b64).unwrap_or_default();
    let truncated = size > FILE_READ_MAX || (bytes.len() as u64) > FILE_READ_MAX;
    bytes.truncate(FILE_READ_MAX as usize);
    let (content, binary) = decode_file_content(&bytes, truncated);
    Ok(FileReadResult {
        path: target_path,
        content,
        size: size.max(bytes.len() as u64),
        binary,
        truncated,
    })
}

/// 原子写回 SSH 远端文本文件（内容通过 Base64 + stdin 传输，零 shell 注入）。
pub(crate) async fn remote_write_file(
    host: &RemoteHost,
    password: Option<&str>,
    cwd: &str,
    path: &str,
    content: &str,
) -> HostResult<String> {
    let guard =
        remote_target_guard_script(cwd, Some(path), true).map_err(|msg| HostError { msg })?;
    let encoded = base64_encode(content.as_bytes());
    let script = format!(
        "{guard}\n\
         tmp=\"$target.zhuye.$$.tmp\"\n\
         base64 -d > \"$tmp\" 2>/dev/null || base64 -D > \"$tmp\"\n\
         mv -f -- \"$tmp\" \"$target\" || {{ rm -f -- \"$tmp\"; exit 45; }}\n\
         printf '%s' \"$target\""
    );
    let out = run_remote_ws_cmd(
        host,
        password,
        &script,
        Some(encoded.as_bytes()),
        REMOTE_WS_TIMEOUT,
    )
    .await
    .map_err(HostError::from)?;
    if !out.success {
        return Err(HostError {
            msg: String::from_utf8_lossy(&out.stderr).trim().to_string(),
        });
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// 在 SSH 远端工作区按子串（或本地 BM25 二次排序）搜索文件内容。
pub(crate) async fn remote_search_files(
    host: &RemoteHost,
    password: Option<&str>,
    cwd: &str,
    query: &str,
    path: Option<&str>,
    max_results: Option<usize>,
    rank: Option<SearchRank>,
) -> HostResult<FileSearchResult> {
    if query.is_empty() {
        return Ok(FileSearchResult {
            root: cwd.to_string(),
            query: String::new(),
            hits: Vec::new(),
            truncated: false,
        });
    }
    let guard = remote_target_guard_script(cwd, path, false).map_err(|msg| HostError { msg })?;
    let cap = max_results.unwrap_or(200).clamp(1, 500);
    let q_quoted = sh_quote(query);
    let cap_plus_one = cap + 1;
    let script = format!(
        "{guard}\n\
         [ -d \"$target\" ] || {{ echo \"not a directory: $target\" >&2; exit 44; }}\n\
         printf '__ROOT__\\t%s\\n' \"$target\"\n\
         if command -v rg >/dev/null 2>&1; then\n\
           rg -n -F --no-heading --max-count 20 --glob '!.git' --glob '!node_modules' --glob '!target' -- {q_quoted} \"$target\" | head -n {cap_plus_one} || true\n\
         else\n\
           grep -rnF --exclude-dir=.git --exclude-dir=node_modules --exclude-dir=target --exclude-dir=dist --exclude-dir=build -- {q_quoted} \"$target\" 2>/dev/null | head -n {cap_plus_one} || true\n\
         fi"
    );
    let out = run_remote_ws_cmd(host, password, &script, None, REMOTE_WS_TIMEOUT)
        .await
        .map_err(HostError::from)?;
    if !out.success && out.stdout.is_empty() {
        return Err(HostError {
            msg: String::from_utf8_lossy(&out.stderr).trim().to_string(),
        });
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut lines = text.lines();
    let root = lines
        .next()
        .and_then(|l| l.strip_prefix("__ROOT__\t"))
        .unwrap_or(cwd)
        .to_string();
    let mut hits: Vec<FileSearchHit> = Vec::new();
    let mut truncated = false;
    for raw in lines {
        if hits.len() >= cap {
            truncated = true;
            break;
        }
        let mut split1 = raw.splitn(3, ':');
        let Some(p) = split1.next() else { continue };
        let Some(ln_str) = split1.next() else {
            continue;
        };
        let Ok(line_no) = ln_str.trim().parse::<usize>() else {
            continue;
        };
        let ctx = split1.next().unwrap_or("");
        hits.push(FileSearchHit {
            path: p.to_string(),
            line: line_no,
            context: ctx.chars().take(240).collect(),
        });
    }
    if rank.unwrap_or_default() == SearchRank::Bm25 && !hits.is_empty() {
        let terms = zhuye_tools::bm25::tokenize(query);
        if !terms.is_empty() {
            let pairs: Vec<(usize, String)> = hits
                .iter()
                .enumerate()
                .map(|(i, h)| (i, h.context.clone()))
                .collect();
            let ranked = zhuye_tools::bm25::rank_lines(&terms, &pairs, 1.2, 0.75);
            hits = ranked
                .into_iter()
                .take(cap)
                .map(|r| hits[r.line_no].clone())
                .collect();
        }
    }
    Ok(FileSearchResult {
        root,
        query: query.to_string(),
        hits,
        truncated,
    })
}
