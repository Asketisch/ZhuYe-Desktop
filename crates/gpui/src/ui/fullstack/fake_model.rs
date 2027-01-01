//! 进程内可分块 OpenAI 假模型：`std::thread` + `TcpListener`，按 SSE 帧写出。
//!
//! 不用 wiremock（不能稳定分块），也不用引擎 `MockClient`（依赖进程级环境变量）。

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use serde_json::{Value, json};

/// 假模型一次应答脚本。
#[derive(Debug, Clone)]
pub enum FakeModelReply {
    /// 按片段写出正文 `delta.content`。
    TextDeltas(Vec<String>),
    /// 先写 `reasoning_content` 思考增量，再写正文增量。
    ThinkingDeltas {
        thinking: Vec<String>,
        text: Vec<String>,
    },
    /// 一次完整的函数工具调用。
    ToolCall { name: String, arguments: Value },
    /// 工具名先到，参数按片段写出，用来观察参数增量。
    ToolCallChunks {
        name: String,
        argument_chunks: Vec<String>,
    },
    /// 直接返回 HTTP 错误，不进入 SSE。
    HttpError { status: u16, body: String },
    /// 写出前缀 SSE 后立刻断开 TCP，模拟中途断流。
    DisconnectAfter { frames: Vec<String> },
    /// 写出前缀后挂起，直到测试调用 [`FakeOpenAiModel::release`]。
    HangUntilRelease {
        frames_before_hang: Vec<String>,
        frames_after_release: Vec<String>,
    },
}

/// 假模型已收到的一次 HTTP 请求。
#[derive(Debug, Clone)]
pub struct RecordedRequest {
    pub method: String,
    pub path: String,
    pub body: String,
}

struct Shared {
    replies: Mutex<VecDeque<FakeModelReply>>,
    requests: Mutex<Vec<RecordedRequest>>,
    hang_released: Mutex<bool>,
    hang_cv: Condvar,
    stop: AtomicBool,
}

/// 绑定 `127.0.0.1:0` 的本地 OpenAI Chat Completions 假端点。
pub struct FakeOpenAiModel {
    base_url: String,
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl FakeOpenAiModel {
    /// 启动后台监听线程；脚本按请求顺序出队。
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("绑定假模型端口");
        listener
            .set_nonblocking(false)
            .expect("假模型监听改为阻塞 accept");
        let addr = listener.local_addr().expect("读取假模型监听地址");
        let shared = Arc::new(Shared {
            replies: Mutex::new(VecDeque::new()),
            requests: Mutex::new(Vec::new()),
            hang_released: Mutex::new(false),
            hang_cv: Condvar::new(),
            stop: AtomicBool::new(false),
        });
        let thread_shared = Arc::clone(&shared);
        let thread = thread::Builder::new()
            .name("zhuye-fake-openai".into())
            .spawn(move || serve_loop(listener, thread_shared))
            .expect("派生假模型线程");
        Self {
            base_url: format!("http://{addr}"),
            shared,
            thread: Some(thread),
        }
    }

    /// 供配置写入的 OpenAI 兼容 base_url（不含路径后缀）。
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// 追加一条应答脚本。
    pub fn push_reply(&self, reply: FakeModelReply) {
        self.shared.replies.lock().unwrap().push_back(reply);
    }

    /// 放行当前（或下一次）挂起应答。
    pub fn release(&self) {
        *self.shared.hang_released.lock().unwrap() = true;
        self.shared.hang_cv.notify_all();
    }

    /// 已记录的请求体快照。
    pub fn recorded_requests(&self) -> Vec<RecordedRequest> {
        self.shared.requests.lock().unwrap().clone()
    }
}

impl Drop for FakeOpenAiModel {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        self.release();
        let _ = TcpStream::connect(self.base_url.trim_start_matches("http://"));
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn serve_loop(listener: TcpListener, shared: Arc<Shared>) {
    while !shared.stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, _)) => {
                if shared.stop.load(Ordering::SeqCst) {
                    break;
                }
                handle_connection(stream, &shared);
            }
            Err(_) => break,
        }
    }
}

fn handle_connection(mut stream: TcpStream, shared: &Shared) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));
    loop {
        if shared.stop.load(Ordering::SeqCst) {
            break;
        }
        let Some((method, path, body)) = read_http_request(&mut stream) else {
            break;
        };
        shared.requests.lock().unwrap().push(RecordedRequest {
            method: method.clone(),
            path: path.clone(),
            body: body.clone(),
        });
        if method.eq_ignore_ascii_case("GET") {
            let payload = br#"{"data":[]}"#;
            let _ = write_http_response(&mut stream, 200, "application/json", payload, false);
            continue;
        }
        let reply =
            shared
                .replies
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(FakeModelReply::HttpError {
                    status: 500,
                    body: "fake model script exhausted".into(),
                });
        if write_reply(&mut stream, shared, reply).is_err() {
            break;
        }
    }
}

fn write_reply(
    stream: &mut TcpStream,
    shared: &Shared,
    reply: FakeModelReply,
) -> std::io::Result<()> {
    match reply {
        FakeModelReply::HttpError { status, body } => {
            write_http_response(stream, status, "application/json", body.as_bytes(), false)
        }
        FakeModelReply::TextDeltas(parts) => write_sse_stream(stream, text_frames(&parts), true),
        FakeModelReply::ThinkingDeltas { thinking, text } => {
            let mut frames = thinking_frames(&thinking);
            frames.extend(text_frames(&text));
            write_sse_stream(stream, frames, true)
        }
        FakeModelReply::ToolCall { name, arguments } => {
            // 工具调用以 `tool_calls` 收口，不能再追加正文 `stop` 终帧。
            write_sse_headers(stream)?;
            for frame in tool_frames(&name, &arguments) {
                write_http_chunk(stream, frame.as_bytes())?;
            }
            finish_http_chunks(stream)
        }
        FakeModelReply::ToolCallChunks {
            name,
            argument_chunks,
        } => {
            write_sse_headers(stream)?;
            for frame in tool_chunk_frames(&name, &argument_chunks) {
                write_http_chunk(stream, frame.as_bytes())?;
            }
            finish_http_chunks(stream)
        }
        FakeModelReply::DisconnectAfter { frames } => {
            write_sse_headers(stream)?;
            for frame in frames {
                write_http_chunk(stream, frame.as_bytes())?;
            }
            let _ = stream.shutdown(Shutdown::Both);
            Ok(())
        }
        FakeModelReply::HangUntilRelease {
            frames_before_hang,
            frames_after_release,
        } => {
            write_sse_headers(stream)?;
            for frame in frames_before_hang {
                write_http_chunk(stream, frame.as_bytes())?;
            }
            wait_until_released(shared);
            for frame in frames_after_release {
                write_http_chunk(stream, frame.as_bytes())?;
            }
            write_http_chunk(stream, finish_frames("stop").concat().as_bytes())?;
            finish_http_chunks(stream)
        }
    }
}

fn wait_until_released(shared: &Shared) {
    let mut released = shared.hang_released.lock().unwrap();
    while !*released && !shared.stop.load(Ordering::SeqCst) {
        released = shared.hang_cv.wait(released).unwrap();
    }
    // 下一次挂起需要重新放行，避免一次 release 穿透后续脚本。
    *released = false;
}

fn write_sse_stream(
    stream: &mut TcpStream,
    frames: Vec<String>,
    finish: bool,
) -> std::io::Result<()> {
    write_sse_headers(stream)?;
    for frame in frames {
        write_http_chunk(stream, frame.as_bytes())?;
    }
    if finish {
        for frame in finish_frames("stop") {
            write_http_chunk(stream, frame.as_bytes())?;
        }
    }
    finish_http_chunks(stream)
}

fn text_frames(parts: &[String]) -> Vec<String> {
    parts
        .iter()
        .map(|part| openai_chunk(json!({ "content": part }), None))
        .collect()
}

fn thinking_frames(parts: &[String]) -> Vec<String> {
    parts
        .iter()
        .map(|part| openai_chunk(json!({ "reasoning_content": part }), None))
        .collect()
}

fn tool_frames(name: &str, arguments: &Value) -> Vec<String> {
    let args = serde_json::to_string(arguments).unwrap_or_else(|_| "{}".into());
    tool_chunk_frames(name, &[args])
}

/// 先写出工具名，再按片段追加 `arguments`，最后以 `tool_calls` 收口。
fn tool_chunk_frames(name: &str, argument_chunks: &[String]) -> Vec<String> {
    let mut frames = vec![openai_chunk(
        json!({
            "tool_calls": [{
                "index": 0,
                "id": "call-fullstack-1",
                "type": "function",
                "function": { "name": name, "arguments": "" }
            }]
        }),
        None,
    )];
    for chunk in argument_chunks {
        frames.push(openai_chunk(
            json!({
                "tool_calls": [{
                    "index": 0,
                    "function": { "arguments": chunk }
                }]
            }),
            None,
        ));
    }
    frames.push(openai_chunk(json!({}), Some("tool_calls")));
    frames.push(format!(
        "data: {}\n\n",
        json!({
            "id": "chatcmpl-fullstack",
            "model": "fullstack-fake",
            "choices": [],
            "usage": { "prompt_tokens": 8, "completion_tokens": 4 }
        })
    ));
    frames.push("data: [DONE]\n\n".into());
    frames
}

fn finish_frames(reason: &str) -> Vec<String> {
    vec![
        openai_chunk(json!({}), Some(reason)),
        format!(
            "data: {}\n\n",
            json!({
                "id": "chatcmpl-fullstack",
                "model": "fullstack-fake",
                "choices": [],
                "usage": { "prompt_tokens": 8, "completion_tokens": 4 }
            })
        ),
        "data: [DONE]\n\n".into(),
    ]
}

fn openai_chunk(delta: Value, finish_reason: Option<&str>) -> String {
    format!(
        "data: {}\n\n",
        json!({
            "id": "chatcmpl-fullstack",
            "model": "fullstack-fake",
            "choices": [{
                "index": 0,
                "delta": delta,
                "finish_reason": finish_reason
            }]
        })
    )
}

fn write_sse_headers(stream: &mut TcpStream) -> std::io::Result<()> {
    stream.write_all(
        b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nTransfer-Encoding: chunked\r\nConnection: keep-alive\r\n\r\n",
    )?;
    stream.flush()
}

fn write_http_chunk(stream: &mut TcpStream, data: &[u8]) -> std::io::Result<()> {
    write!(stream, "{:x}\r\n", data.len())?;
    stream.write_all(data)?;
    stream.write_all(b"\r\n")?;
    stream.flush()
}

fn finish_http_chunks(stream: &mut TcpStream) -> std::io::Result<()> {
    stream.write_all(b"0\r\n\r\n")?;
    stream.flush()
}

fn write_http_response(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &[u8],
    _chunked: bool,
) -> std::io::Result<()> {
    let reason = if status == 200 { "OK" } else { "ERROR" };
    write!(
        stream,
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n",
        body.len()
    )?;
    stream.write_all(body)?;
    stream.flush()
}

fn read_http_request(stream: &mut TcpStream) -> Option<(String, String, String)> {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 1024];
    loop {
        let n = stream.read(&mut tmp).ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(header_end) = find_header_end(&buf) {
            let headers = String::from_utf8_lossy(&buf[..header_end]).into_owned();
            let mut lines = headers.split("\r\n");
            let request_line = lines.next().unwrap_or("");
            let mut parts = request_line.split_whitespace();
            let method = parts.next().unwrap_or("GET").to_string();
            let path = parts.next().unwrap_or("/").to_string();
            let content_length = lines
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse::<usize>().ok())
                        .flatten()
                })
                .unwrap_or(0);
            let mut body = buf[header_end + 4..].to_vec();
            while body.len() < content_length {
                let n = stream.read(&mut tmp).ok()?;
                if n == 0 {
                    break;
                }
                body.extend_from_slice(&tmp[..n]);
            }
            body.truncate(content_length);
            let body = String::from_utf8_lossy(&body).into_owned();
            return Some((method, path, body));
        }
        if buf.len() > 1024 * 1024 {
            return None;
        }
    }
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}
