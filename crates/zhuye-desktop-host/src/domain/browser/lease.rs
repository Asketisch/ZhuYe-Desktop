//! 标签页控制权租约（Session Lease）与 `USER_TAKEOVER` / `USER_STOP` 仲裁状态机。
//!
//! 保证「人机共控同一页」时不发生无声冲突：
//! - Agent 操作前申请租约，操作期间持有 `AgentActive`；
//! - 若遇到高危动作需挂起审批，进入 `ParkedOpPending`；
//! - 用户随时可点击「接管（Take Over）」或「停止（Stop）」中断当前 Agent 操作；
//!   在 `UserTakeover` 期间，Agent 任何写/导航动作都会收到结构化的 `USER_TAKEOVER` 中止，
//!   引导模型礼貌暂停并等待用户交还控制权（完成登录 / 2FA / 人机校验等）。

use std::fmt;

use zhuye_browser_ipc::LeaseStateDto;

/// 标签页控制权租约内部状态机。
#[derive(Debug, Clone, PartialEq)]
pub enum TabLease {
    /// 空闲态：用户与 Agent 均可直接触发动作。
    Idle,
    /// Agent 正在驱动该标签页。
    AgentActive {
        /// 持有者会话 ID。
        owner_session: String,
        /// 当前动作描述。
        action_label: String,
        /// 可选的归一化光标坐标 `(0..1, 0..1)`。
        cursor_norm: Option<(f64, f64)>,
        /// 获取租约的毫秒时间戳。
        acquired_at_ms: u64,
    },
    /// 挂起的高危操作正在等待人工审批确认（Parked Op）。
    ParkedOpPending {
        /// 发起者会话 ID。
        owner_session: String,
        /// 操作摘要。
        summary: String,
        /// 目标 URL（若有）。
        target_url: Option<String>,
    },
    /// 用户显式接管（`USER_TAKEOVER`）。
    UserTakeover {
        /// 可选接管原因。
        reason: Option<String>,
        /// 接管时间戳（毫秒）。
        taken_at_ms: u64,
    },
}

impl Default for TabLease {
    fn default() -> Self {
        Self::Idle
    }
}

impl TabLease {
    /// 转换为对外传输的 DTO。
    pub fn to_dto(&self) -> LeaseStateDto {
        match self {
            Self::Idle => LeaseStateDto::Idle,
            Self::AgentActive {
                owner_session,
                action_label,
                cursor_norm,
                acquired_at_ms,
            } => LeaseStateDto::AgentActive {
                owner_session: owner_session.clone(),
                action_label: action_label.clone(),
                cursor_norm: *cursor_norm,
                acquired_at_ms: *acquired_at_ms,
            },
            Self::ParkedOpPending {
                owner_session,
                summary,
                target_url,
            } => LeaseStateDto::ParkedOpPending {
                owner_session: owner_session.clone(),
                summary: summary.clone(),
                target_url: target_url.clone(),
            },
            Self::UserTakeover {
                reason,
                taken_at_ms,
            } => LeaseStateDto::UserTakeover {
                reason: reason.clone(),
                taken_at_ms: *taken_at_ms,
            },
        }
    }

    /// 尝试为 `session_id` 获取 Agent 操作租约。
    pub fn acquire_agent(
        &mut self,
        session_id: &str,
        action_label: impl Into<String>,
        cursor_norm: Option<(f64, f64)>,
        now_ms: u64,
    ) -> Result<(), ActuatorAbortReason> {
        match self {
            Self::Idle => {
                *self = Self::AgentActive {
                    owner_session: session_id.to_string(),
                    action_label: action_label.into(),
                    cursor_norm,
                    acquired_at_ms: now_ms,
                };
                Ok(())
            }
            Self::AgentActive { owner_session, .. } if owner_session == session_id => {
                *self = Self::AgentActive {
                    owner_session: session_id.to_string(),
                    action_label: action_label.into(),
                    cursor_norm,
                    acquired_at_ms: now_ms,
                };
                Ok(())
            }
            Self::AgentActive { owner_session, .. }
            | Self::ParkedOpPending { owner_session, .. } => {
                Err(ActuatorAbortReason::LeaseConflict {
                    holder: owner_session.clone(),
                })
            }
            Self::UserTakeover { reason, .. } => Err(ActuatorAbortReason::UserTakeover {
                reason: reason.clone(),
            }),
        }
    }

    /// 挂起为等待高危 Parked Op 审批状态。
    pub fn enter_parked_op(
        &mut self,
        session_id: &str,
        summary: impl Into<String>,
        target_url: Option<String>,
    ) -> Result<(), ActuatorAbortReason> {
        match self {
            Self::UserTakeover { reason, .. } => Err(ActuatorAbortReason::UserTakeover {
                reason: reason.clone(),
            }),
            Self::AgentActive { owner_session, .. } if owner_session != session_id => {
                Err(ActuatorAbortReason::LeaseConflict {
                    holder: owner_session.clone(),
                })
            }
            _ => {
                *self = Self::ParkedOpPending {
                    owner_session: session_id.to_string(),
                    summary: summary.into(),
                    target_url,
                };
                Ok(())
            }
        }
    }

    /// 用户触发接管（`USER_TAKEOVER`），覆盖任何活跃或挂起状态。
    pub fn trigger_user_takeover(&mut self, reason: Option<String>, now_ms: u64) {
        *self = Self::UserTakeover {
            reason,
            taken_at_ms: now_ms,
        };
    }

    /// 用户点击「停止」：中止 Agent 当前动作并回到空闲态（不锁定接管）。
    pub fn trigger_user_stop(&mut self) {
        if matches!(
            self,
            Self::AgentActive { .. } | Self::ParkedOpPending { .. }
        ) {
            *self = Self::Idle;
        }
    }

    /// 用户点「交还控制权给 Agent」：退出接管回到空闲态。
    pub fn release_user_takeover(&mut self) {
        if matches!(self, Self::UserTakeover { .. }) {
            *self = Self::Idle;
        }
    }

    /// Agent 单步动作结束后释放租约（若期间用户已接管，则尊重 `UserTakeover` 不回滚）。
    pub fn release_agent(&mut self, session_id: &str) {
        match self {
            Self::AgentActive { owner_session, .. }
            | Self::ParkedOpPending { owner_session, .. }
                if owner_session == session_id =>
            {
                *self = Self::Idle;
            }
            _ => {}
        }
    }

    /// 判断当前是否处于用户接管态。
    pub fn is_user_takeover(&self) -> bool {
        matches!(self, Self::UserTakeover { .. })
    }

    /// 判断 Agent 是否正在驱动。
    pub fn is_agent_active(&self) -> bool {
        matches!(self, Self::AgentActive { .. })
    }
}

/// Actuator 中止或拒止原因（向模型返回明确语义而非笼统报错）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActuatorAbortReason {
    /// 用户显式接管了当前页面（模型应停止操作并向用户确认后再继续）。
    UserTakeover {
        /// 用户接管附带原因。
        reason: Option<String>,
    },
    /// 用户点击了停止当前浏览器动作。
    UserStop,
    /// 被浏览器安全策略拒绝（如非法协议、敏感内网探测或域名黑名单）。
    PolicyDenied(String),
    /// 其他会话正在占用同一标签页租约。
    LeaseConflict {
        /// 当前租约持有会话 ID。
        holder: String,
    },
}

impl fmt::Display for ActuatorAbortReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UserTakeover { reason: Some(r) } => {
                write!(
                    f,
                    "USER_TAKEOVER: 用户已接管该标签页（{r}），请暂停对页面的修改并等待用户交还控制权"
                )
            }
            Self::UserTakeover { reason: None } => {
                write!(
                    f,
                    "USER_TAKEOVER: 用户已接管该标签页，请暂停对页面的修改并等待用户交还控制权"
                )
            }
            Self::UserStop => {
                write!(f, "USER_STOP: 用户已中止当前浏览器操作")
            }
            Self::PolicyDenied(msg) => write!(f, "POLICY_DENIED: {msg}"),
            Self::LeaseConflict { holder } => {
                write!(
                    f,
                    "LEASE_CONFLICT: 标签页正由会话 {holder} 操控，请先新建标签页"
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lease_lifecycle_respects_takeover_and_conflict() {
        let mut lease = TabLease::Idle;
        assert!(lease.acquire_agent("s1", "导航至页面", None, 100).is_ok());
        assert!(lease.is_agent_active());

        // 另一会话争抢同一 Tab 应报 LeaseConflict。
        assert_eq!(
            lease.acquire_agent("s2", "点击", None, 120),
            Err(ActuatorAbortReason::LeaseConflict {
                holder: "s1".into()
            })
        );

        // 用户触发 Takeover 后，即使原持有会话 s1 也必须被拦截。
        lease.trigger_user_takeover(Some("完成登录验证".into()), 200);
        assert!(lease.is_user_takeover());
        // release_agent 不得意外解除 UserTakeover。
        lease.release_agent("s1");
        assert!(lease.is_user_takeover());
        assert!(matches!(
            lease.acquire_agent("s1", "继续点击", None, 250),
            Err(ActuatorAbortReason::UserTakeover { .. })
        ));

        // 用户交还控制权后恢复可申请。
        lease.release_user_takeover();
        assert_eq!(lease, TabLease::Idle);
        assert!(
            lease
                .acquire_agent("s1", "继续点击", Some((0.5, 0.5)), 300)
                .is_ok()
        );
    }

    #[test]
    fn user_stop_clears_active_and_parked_states() {
        let mut lease = TabLease::Idle;
        lease
            .enter_parked_op("s1", "提交付款表单", Some("https://pay.example.com".into()))
            .unwrap();
        lease.trigger_user_stop();
        assert_eq!(lease, TabLease::Idle);
    }
}
