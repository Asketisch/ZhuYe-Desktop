#!/usr/bin/env python3
"""把桌面配置或上游 CLI 场景配置写入隔离 HOME，不输出凭据。"""
from __future__ import annotations

import json
import os
from pathlib import Path
import sys
import tomllib


PROVIDER_SECTIONS = ('model_group', 'provider_group', 'anthropic', 'openai', 'ollama')
MODEL_SECTIONS = (
    'config_version', *PROVIDER_SECTIONS, 'model', 'context_windows', 'model_discovery',
    'routing', 'subagent_models', 'subagent_providers',
)


def quoted(value: str) -> str:
    return json.dumps(value, ensure_ascii=False).replace('\x7f', '\\u007f')


def toml_value(value: object) -> str:
    # 模型配置的键、数组和内联表可以无损重组，无需额外安装 TOML 写入库。
    if isinstance(value, dict):
        entries = ', '.join(f'{quoted(key)} = {toml_value(item)}' for key, item in value.items())
        return '{ ' + entries + ' }'
    if isinstance(value, list):
        return '[' + ', '.join(toml_value(item) for item in value) + ']'
    if isinstance(value, str):
        return quoted(value)
    if isinstance(value, (bool, int, float)):
        return str(value).lower()
    raise ValueError('模型配置包含不支持的数据类型')


def desktop_config_toml(config: dict) -> str:
    if not any(config.get(section) for section in PROVIDER_SECTIONS):
        raise ValueError('缺少模型提供方')
    active = config.get('active', {})
    if not isinstance(active, dict):
        raise ValueError('活跃模型设置必须为表')
    model_config = {key: config[key] for key in MODEL_SECTIONS if key in config}
    model_config['active'] = {key: active[key] for key in ('group', 'provider', 'credential') if key in active}
    model_config['hooks'] = {'enabled': []}
    return ''.join(f'{key} = {toml_value(value)}\n' for key, value in model_config.items())


def prepare(source: Path, destination: Path) -> None:
    config = tomllib.loads(source.read_text(encoding='utf-8'))
    endpoint = config.get('endpoint')
    if isinstance(endpoint, dict) and 'active' not in config:
        if not isinstance(endpoint.get('base_url'), str) or not endpoint['base_url'].strip():
            raise ValueError('缺少模型端点')
        if not isinstance(endpoint.get('model'), str) or not endpoint['model'].strip():
            raise ValueError('缺少模型名称')
        if endpoint.get('endpoint', 'openai') not in ('openai', 'anthropic', 'ollama'):
            raise ValueError('不支持的协议类型')
        root = Path(__file__).resolve().parents[2]
        sys.dont_write_bytecode = True
        sys.path.insert(0, str(root / 'zhuye-agent' / 'tests' / 'live'))
        from cli_e2e_lib import engine_config_toml, scalars
        isolated = engine_config_toml(scalars({'endpoint': endpoint}), extra_toml='[hooks]\nenabled = []')
    else:
        isolated = desktop_config_toml(config)
    fd = os.open(destination, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
    with os.fdopen(fd, 'wb') as output:
        os.chmod(destination, 0o600)
        output.write(isolated.encode('utf-8'))


if __name__ == '__main__':
    try:
        if len(sys.argv) != 3:
            raise ValueError('需要源文件和目标文件')
        prepare(Path(sys.argv[1]), Path(sys.argv[2]))
    except (OSError, ValueError, UnicodeError, ImportError, tomllib.TOMLDecodeError):
        print('无法准备实模型配置，请检查文件格式和必填项', file=sys.stderr)
        sys.exit(1)
