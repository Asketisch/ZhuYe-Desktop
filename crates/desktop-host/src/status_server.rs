//! 历史 `/status` 门面模块：底层已升级并收敛至 [`crate::tailscale_server`]。
//!
//! 保留对外 `pub(crate)` 签名与基础 HTTP 回归单测，确保现有测试及调用方零破坏迁移。

use crate::state::MinimalAgent;

#[cfg(test)]
pub fn status_server_hint() -> String {
    crate::tailscale_server::status_server_hint()
}

pub fn running_port() -> Option<u16> {
    crate::tailscale_server::running_port()
}

pub async fn start(
    agent: MinimalAgent,
    port: u16,
    token: Option<String>,
) -> std::io::Result<u16> {
    crate::tailscale_server::start(agent, port, token).await
}

pub async fn stop() {
    crate::tailscale_server::stop().await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::MinimalAgent;
    use std::sync::LazyLock;
    use tokio::sync::Mutex;

    static STATUS_TEST_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

    #[tokio::test]
    async fn start_stop_roundtrip() {
        let _guard = STATUS_TEST_LOCK.lock().await;
        let agent = MinimalAgent::new_empty_isolated();
        let port = start(agent, 0, None).await.expect("start");
        assert_ne!(port, 0);
        assert_eq!(running_port(), Some(port));
        assert!(status_server_hint().contains(&format!(":{port}/status")));

        let url = format!("http://127.0.0.1:{port}/status");
        let resp = reqwest::get(&url).await.expect("GET /status");
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = resp.json().await.expect("json");
        assert_eq!(body["status"], "ok");
        assert!(body.get("model").is_some());

        stop().await;
        assert_eq!(running_port(), None);
    }

    #[tokio::test]
    async fn token_protects_endpoint() {
        let _guard = STATUS_TEST_LOCK.lock().await;
        let agent = MinimalAgent::new_empty_isolated();
        let port = start(agent, 0, Some("sekrit".into()))
            .await
            .expect("start");
        let base = format!("http://127.0.0.1:{port}");
        let client = reqwest::Client::new();

        let r401 = client.get(format!("{base}/status")).send().await.unwrap();
        assert_eq!(r401.status(), 401);

        let r_wrong = client
            .get(format!("{base}/status?token=wrong"))
            .send()
            .await
            .unwrap();
        assert_eq!(r_wrong.status(), 401);

        let r_query = client
            .get(format!("{base}/status?token=sekrit"))
            .send()
            .await
            .unwrap();
        assert_eq!(r_query.status(), 200);

        let r_bearer = client
            .get(format!("{base}/status"))
            .bearer_auth("sekrit")
            .send()
            .await
            .unwrap();
        assert_eq!(r_bearer.status(), 200);

        stop().await;
    }

    #[tokio::test]
    async fn path_and_method_guards() {
        let _guard = STATUS_TEST_LOCK.lock().await;
        let agent = MinimalAgent::new_empty_isolated();
        let port = start(agent, 0, None).await.expect("start");
        let client = reqwest::Client::new();

        let r404 = client
            .get(format!("http://127.0.0.1:{port}/nonexistent"))
            .send()
            .await
            .unwrap();
        assert_eq!(r404.status(), 404);

        let r405 = client
            .post(format!("http://127.0.0.1:{port}/status"))
            .send()
            .await
            .unwrap();
        assert_eq!(r405.status(), 405);

        stop().await;
    }
}
