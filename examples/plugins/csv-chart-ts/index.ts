// TypeScript WASM 桌面端渲染器样板（使用 @bytecodealliance/componentize-js + jco 编译）。
// 目标 world：zhuye:desktop/desktop-renderer@0.1.0
// 编译示例：
//   npx jco componentize index.js \
//     --wit ../../../crates/desktop-host/src/desktop_plugins/wit \
//     --world-name desktop-renderer -o plugin.wasm

export const providers = {
  mention(_prefix: string, _queryJson: string): string {
    return "[]";
  },

  renderFence(_lang: string, content: string, _metaJson: string): string {
    const points = content
      .split(/\r?\n/)
      .map((line) => line.trim())
      .filter((line) => line.length > 0)
      .map((line) => {
        const [label, val] = line.split(",");
        return { label: (label ?? "").trim(), value: Number((val ?? "0").trim()) || 0 };
      });

    return JSON.stringify({
      type: "chart",
      id: "csv-chart-root",
      kind: "bar",
      title: "CSV Chart (TS WASM)",
      series: [{ name: "series-1", points }],
    });
  },

  renderToolCard(_toolName: string, _payloadJson: string): string {
    throw new Error("unhandled");
  },

  renderCustomCard(_kind: string, _payloadJson: string): string {
    throw new Error("unhandled");
  },
};
