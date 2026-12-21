"""Python WASM 桌面端提及源样板（使用 componentize-py 编译）。

编译示例：
  componentize-py -d ../../../crates/desktop-host/src/desktop_plugins/wit \
    -w desktop-renderer bindings bindings_out
  componentize-py -d ../../../crates/desktop-host/src/desktop_plugins/wit \
    -w desktop-renderer componentize app -o plugin.wasm
"""

import json

LINKS = [
    {"id": "arch", "label": "架构文档", "detail": "docs/architecture/architecture.md"},
    {"id": "api", "label": "桌面插件 API", "detail": "docs/plugins/desktop-api.md"},
    {"id": "caps", "label": "能力矩阵", "detail": "docs/architecture/capabilities.md"},
]


class Providers:
    def mention(self, _prefix: str, query_json: str) -> str:
        query = json.loads(query_json or "{}").get("query", "").strip().lower()
        hits = [
            item
            for item in LINKS
            if not query or query in item["id"].lower() or query in item["label"].lower()
        ]
        return json.dumps(hits, ensure_ascii=False)

    def render_fence(self, _lang: str, _content: str, _meta_json: str) -> str:
        raise ValueError("unhandled")

    def render_tool_card(self, _tool_name: str, _payload_json: str) -> str:
        raise ValueError("unhandled")

    def render_custom_card(self, _kind: str, _payload_json: str) -> str:
        raise ValueError("unhandled")
