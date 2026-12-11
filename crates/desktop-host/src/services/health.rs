//! 健康探针服务 —— 应用存活探针与版本回读。

use serde::Serialize;

/// `ping` 的响应体。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PingResp {
    /// 固定为 `"pong"` —— 探测通路可用时恒返该值。
    pub msg: String,
    /// 应用版本（由调用方二进制传入 `CARGO_PKG_VERSION`）。
    pub version: String,
}

/// 存活探针：返回固定 `"pong"` 与应用版本。
pub fn ping(version: &str) -> PingResp {
    PingResp {
        msg: "pong".into(),
        version: version.into(),
    }
}
