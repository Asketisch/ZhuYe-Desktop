//! JSON 参数抽取与 `HostResult` 响应映射辅助工具。

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use zhuye_desktop_host::HostError;
use zhuye_protocol::{ThreadId, TurnId};

pub fn err_msg(msg: impl Into<String>) -> Value {
    json!({ "msg": msg.into() })
}

pub fn from_host_err(err: HostError) -> Value {
    json!({ "msg": err.msg })
}

pub fn to_json_res<T: Serialize>(res: Result<T, HostError>) -> Result<Value, Value> {
    match res {
        Ok(val) => serde_json::to_value(val).map_err(|e| err_msg(format!("serialize error: {e}"))),
        Err(e) => Err(from_host_err(e)),
    }
}

pub fn ok_json<T: Serialize>(val: T) -> Result<Value, Value> {
    serde_json::to_value(val).map_err(|e| err_msg(format!("serialize error: {e}")))
}

pub fn get_field<'a>(args: &'a Value, camel: &str, snake: &str) -> Option<&'a Value> {
    args.get(camel)
        .filter(|v| !v.is_null())
        .or_else(|| args.get(snake).filter(|v| !v.is_null()))
}

pub fn req_str(args: &Value, camel: &str, snake: &str) -> Result<String, Value> {
    get_field(args, camel, snake)
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| err_msg(format!("missing string argument `{camel}`")))
}

pub fn opt_str(args: &Value, camel: &str, snake: &str) -> Option<String> {
    get_field(args, camel, snake)
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
}

pub fn opt_bool(args: &Value, camel: &str, snake: &str) -> Option<bool> {
    get_field(args, camel, snake).and_then(|v| v.as_bool())
}

pub fn opt_u16(args: &Value, camel: &str, snake: &str) -> Option<u16> {
    get_field(args, camel, snake)
        .and_then(|v| v.as_u64())
        .and_then(|n| u16::try_from(n).ok())
}

pub fn opt_u32(args: &Value, camel: &str, snake: &str) -> Option<u32> {
    get_field(args, camel, snake)
        .and_then(|v| v.as_u64())
        .and_then(|n| u32::try_from(n).ok())
}

pub fn opt_u64(args: &Value, camel: &str, snake: &str) -> Option<u64> {
    get_field(args, camel, snake).and_then(|v| v.as_u64())
}

pub fn opt_usize(args: &Value, camel: &str, snake: &str) -> Option<usize> {
    get_field(args, camel, snake)
        .and_then(|v| v.as_u64())
        .and_then(|n| usize::try_from(n).ok())
}

pub fn parse_field<T: DeserializeOwned>(
    args: &Value,
    camel: &str,
    snake: &str,
) -> Result<T, Value> {
    let val = get_field(args, camel, snake)
        .ok_or_else(|| err_msg(format!("missing argument `{camel}`")))?;
    serde_json::from_value(val.clone())
        .map_err(|e| err_msg(format!("invalid argument `{camel}`: {e}")))
}

pub fn parse_opt_field<T: DeserializeOwned>(
    args: &Value,
    camel: &str,
    snake: &str,
) -> Result<Option<T>, Value> {
    let Some(val) = get_field(args, camel, snake) else {
        return Ok(None);
    };
    serde_json::from_value(val.clone())
        .map(Some)
        .map_err(|e| err_msg(format!("invalid argument `{camel}`: {e}")))
}

pub fn parse_thread_id(args: &Value, camel: &str, snake: &str) -> Result<ThreadId, Value> {
    let raw = req_str(args, camel, snake)?;
    ThreadId::parse_str(raw.trim()).map_err(|e| err_msg(format!("invalid thread id '{raw}': {e}")))
}

pub fn parse_opt_turn_id(args: &Value, camel: &str, snake: &str) -> Result<Option<TurnId>, Value> {
    let Some(raw) = opt_str(args, camel, snake) else {
        return Ok(None);
    };
    TurnId::parse_str(raw.trim())
        .map(Some)
        .map_err(|e| err_msg(format!("invalid turn id '{raw}': {e}")))
}
