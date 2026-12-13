//! 流式安全 Markdown 分块切分、语言别名归一与 URL 安全校验。
//!
//! 职责：
//! - 使用状态机按围栏代码块（`` ``` `` / `~~~`）与块级公式（`$$...$$`）切分文段，
//!   已完成块生成稳定哈希键并被缓存复用；末尾未闭合围栏保留为普通 Markdown 原文，
//!   绝不在流式吐字过程中闪烁语法报错；
//! - 借助 `pulldown_cmark` 提取文本中的图片引用以供 `Lightbox` 预加载；
//! - 过滤 `javascript:` 等危险协议，同时放行 `data:image/`、`http(s):`、`mailto:` 与相对路径。

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use pulldown_cmark::{Event, Options, Parser, Tag};

/// 切分后的独立渲染段落。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MarkdownSegment {
    /// 常规 Markdown 段落（含标题、列表、表格、引用及常规代码围栏），交由 `gpui-kit::TextView` 渲染。
    Prose { hash: u64, markdown: String },
    /// 已闭合的 `mermaid` 图表代码围栏（支持图表/源码切换）。
    Mermaid { hash: u64, source: String },
    /// 已闭合的 `$$ ... $$` 块级 LaTeX 数学公式。
    DisplayMath { hash: u64, expr: String },
}

/// 文档中提取的图片引用（支持点击打开 Lightbox）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkdownImageRef {
    pub url: String,
    pub alt: String,
}

/// 计算任意内容哈希键（供流式不可变块复用缓存）。
pub fn stable_hash(kind: &str, text: &str) -> u64 {
    let mut h = DefaultHasher::new();
    kind.hash(&mut h);
    text.hash(&mut h);
    h.finish()
}

/// 归一化代码块语言标识（对齐 `src/components/highlight.ts` 别名表并匹配 Tree-sitter 名称）。
pub fn normalize_lang(raw: &str) -> String {
    let lower = raw.trim().to_ascii_lowercase();
    match lower.as_str() {
        "rs" => "rust",
        "js" | "mjs" | "cjs" => "javascript",
        "ts" => "typescript",
        "sh" | "shell" | "zsh" => "bash",
        "yml" => "yaml",
        "py" | "pyi" => "python",
        "golang" => "go",
        "c++" => "cpp",
        "cs" => "csharp",
        "kt" | "kts" => "kotlin",
        "rb" => "ruby",
        "md" => "markdown",
        "mermaid" | "mmd" => "mermaid",
        other => return other.to_string(),
    }
    .to_string()
}

/// 校验 Markdown 中的链接 / 图片 URL（放行 `data:image/` 与安全协议，拦截脚本注入）。
pub fn safe_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("data:image/") {
        return Some(trimmed.to_string());
    }
    if lower.starts_with("javascript:")
        || lower.starts_with("vbscript:")
        || lower.starts_with("data:")
    {
        return None;
    }
    if let Ok(parsed) = url::Url::parse(trimmed) {
        let scheme = parsed.scheme();
        // 拒绝 `file://` 等本地文件 URI，避免 Markdown 链接诱导外部打开本地敏感路径或应用包。
        if matches!(scheme, "http" | "https" | "mailto") {
            return Some(trimmed.to_string());
        }
        return None;
    }
    // 无 scheme 视作站内或工作区相对路径。
    Some(trimmed.to_string())
}

/// 提取安全净化后的图片引用列表（用于缩略图栏 / Lightbox）。
pub fn extract_images(markdown: &str) -> Vec<MarkdownImageRef> {
    if !markdown.contains("![") {
        return Vec::new();
    }
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    opts.insert(Options::ENABLE_TASKLISTS);

    let mut out = Vec::new();
    let parser = Parser::new_ext(markdown, opts);
    let mut active_url: Option<String> = None;
    let mut active_alt = String::new();
    for ev in parser {
        match ev {
            Event::Start(Tag::Image { dest_url, .. }) => {
                active_url = safe_url(dest_url.as_ref());
                active_alt.clear();
            }
            Event::Text(text) | Event::Code(text) if active_url.is_some() => {
                active_alt.push_str(text.as_ref());
            }
            Event::End(pulldown_cmark::TagEnd::Image) => {
                if let Some(url) = active_url.take() {
                    out.push(MarkdownImageRef {
                        url,
                        alt: active_alt.trim().to_string(),
                    });
                }
                active_alt.clear();
            }
            _ => {}
        }
    }
    out
}

/// 把流式或完整 Markdown 文本拆分成 `Prose` / `Mermaid` / `DisplayMath` 段落序列。
///
/// 未闭合的代码围栏或未闭合的 `$$` 数学块一律保留在 `Prose` 中按普通文本呈现，
/// 等闭合定界符到达后再切换成专属图表/公式段。
pub fn parse_markdown_segments(raw: &str) -> Vec<MarkdownSegment> {
    if raw.is_empty() {
        return Vec::new();
    }
    // 无围栏与块级公式定界符时整段即单一 Prose，跳过逐行扫描与中间缓冲分配。
    if !raw.contains("```") && !raw.contains("~~~") && !raw.contains("$$") {
        if raw.trim().is_empty() {
            return Vec::new();
        }
        return vec![MarkdownSegment::Prose {
            hash: stable_hash("prose", raw),
            markdown: raw.to_string(),
        }];
    }

    let mut segments = Vec::new();
    let mut prose_buf = String::new();
    let mut lines = raw.split_inclusive('\n').peekable();

    let flush_prose = |buf: &mut String, out: &mut Vec<MarkdownSegment>| {
        if !buf.trim().is_empty() {
            let markdown = std::mem::take(buf);
            out.push(MarkdownSegment::Prose {
                hash: stable_hash("prose", &markdown),
                markdown,
            });
        } else {
            buf.clear();
        }
    };

    while let Some(line) = lines.next() {
        let trimmed = line.trim_start();
        let indent_len = line.len() - trimmed.len();
        if indent_len <= 3
            && let Some((fence_char, fence_len, info)) = parse_fence_open(trimmed)
        {
            let lang = normalize_lang(info.split_whitespace().next().unwrap_or(""));
            let mut body = String::new();
            let mut closed = false;
            let mut raw_block = String::from(line);

            for inner in lines.by_ref() {
                raw_block.push_str(inner);
                if is_fence_close(inner.trim_start(), fence_char, fence_len) {
                    closed = true;
                    break;
                }
                body.push_str(inner);
            }

            if closed && lang == "mermaid" {
                flush_prose(&mut prose_buf, &mut segments);
                let src = body.trim_end_matches('\n').to_string();
                segments.push(MarkdownSegment::Mermaid {
                    hash: stable_hash("mermaid", &src),
                    source: src,
                });
            } else {
                // 普通代码围栏与尚未闭合的流式围栏统一留给 Prose 渲染（带 Tree-sitter 高亮与复制按钮）。
                prose_buf.push_str(&raw_block);
            }
            continue;
        }

        // 单行 `$$ ... $$` 或多行 `$$\n...\n$$`。
        if indent_len <= 3 && trimmed.starts_with("$$") {
            let rest = &trimmed[2..];
            if let Some(end_idx) = rest.find("$$")
                && rest[end_idx + 2..].trim().is_empty()
                && !rest[..end_idx].trim().is_empty()
            {
                let expr = rest[..end_idx].trim().to_string();
                flush_prose(&mut prose_buf, &mut segments);
                segments.push(MarkdownSegment::DisplayMath {
                    hash: stable_hash("math", &expr),
                    expr,
                });
                continue;
            }
            if rest.trim().is_empty() {
                let mut expr_buf = String::new();
                let mut raw_math = String::from(line);
                let mut closed = false;
                for inner in lines.by_ref() {
                    raw_math.push_str(inner);
                    if inner.trim() == "$$" {
                        closed = true;
                        break;
                    }
                    expr_buf.push_str(inner);
                }
                if closed && !expr_buf.trim().is_empty() {
                    let expr = expr_buf.trim().to_string();
                    flush_prose(&mut prose_buf, &mut segments);
                    segments.push(MarkdownSegment::DisplayMath {
                        hash: stable_hash("math", &expr),
                        expr,
                    });
                    continue;
                }
                prose_buf.push_str(&raw_math);
                continue;
            }
        }

        prose_buf.push_str(line);
    }

    flush_prose(&mut prose_buf, &mut segments);
    segments
}

fn parse_fence_open(trimmed: &str) -> Option<(char, usize, &str)> {
    let first = trimmed.chars().next()?;
    if first != '`' && first != '~' {
        return None;
    }
    let count = trimmed.chars().take_while(|&c| c == first).count();
    if count < 3 {
        return None;
    }
    let info = trimmed[count..].trim();
    if first == '`' && info.contains('`') {
        return None;
    }
    Some((first, count, info))
}

fn is_fence_close(trimmed: &str, fence_char: char, min_len: usize) -> bool {
    let count = trimmed.chars().take_while(|&c| c == fence_char).count();
    count >= min_len && trimmed[count..].trim().is_empty()
}
