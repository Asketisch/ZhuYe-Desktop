# 原 Tauri + React 桌面端历史归档（只读）

本目录完整归档了纯 Rust + GPUI 重构前（提交 `93909fd2` / `v0.0.8`）的原桌面端代码：

- `src-tauri/`：原 Tauri 2 Rust 后端壳、IPC 命令注册与状态模块
- `src/` / `public/` / `index.html`：原 React 19 + Vite + Zustand 前端源码
- `package.json` / `pnpm-lock.yaml` / `pnpm-workspace.yaml` / `vite.config*.ts` / `vitest.config.ts` / `tsconfig*.json`：原 Node / 前端构建配置

## 归档说明

- 本目录为**只读历史快照**，已通过根 [../../Cargo.toml](../../Cargo.toml) 的 `[workspace].exclude` 隔离，不参与当前工作区编译、CI 流水线及发布门禁（[../../tests/](../../tests/AGENTS.md)）。
- 当前活跃桌面端实现位于 [../../crates/zhuye-gpui/](../../crates/zhuye-gpui/AGENTS.md)（纯 Rust GPUI 原生前端）与 [../../crates/zhuye-desktop-host/](../../crates/zhuye-desktop-host/AGENTS.md)（纯 Rust 宿主机运行时）。
