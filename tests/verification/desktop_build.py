"""仅在构建阶段写桌面物料清单。运行阶段拒绝路径或源码身份不同的产物。"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
# 物料清单目录可用环境变量覆盖（门禁自测需要在隔离目录里构造过期物料）。
_MANIFEST_DIR = os.environ.get('ZHUYE_DESKTOP_MANIFEST_DIR', '').strip()
TARGET = Path(_MANIFEST_DIR) if _MANIFEST_DIR else ROOT / 'target' / 'desktop-verification'
SPECS = {
    'gateway': {'desktop_ipc_bridge': ('desktop-host', '--example', 'ZHUYE_DESKTOP_IPC_BIN'),
                'zhuye-remote-host': ('remote-host', '--bin', 'ZHUYE_REMOTE_HOST_BIN')},
    'native': {'zhuye-desktop': ('gpui', '--bin', 'E2E_APP_BIN')},
}


def git(*args):
    return subprocess.check_output(['git', '--no-optional-locks', *args], cwd=ROOT,
                                   env={**os.environ, 'GIT_NO_LAZY_FETCH': '1'}).strip()


def digest(path):
    with path.open('rb') as stream:
        return hashlib.file_digest(stream, 'sha256').hexdigest()


def identity(kind):
    link = git('rev-parse', 'HEAD:zhuye-agent')
    if git('-C', 'zhuye-agent', 'rev-parse', 'HEAD') != link or git('-C', 'zhuye-agent', 'status', '--porcelain'):
        raise ValueError('引擎检出不匹配或存在改动')
    paths = ['Cargo.toml', 'Cargo.lock', '.cargo', 'crates']
    if kind == 'gateway':
        paths.append(':(exclude)crates/gpui')
    h = hashlib.sha256(git('diff', '--no-ext-diff', '--binary', 'HEAD', '--', *paths))
    for name in git('ls-files', '--others', '--exclude-standard', '-z', '--', *paths).split(b'\0'):
        if name:
            h.update(name + digest(ROOT / os.fsdecode(name)).encode())
    return dict(revision=git('rev-parse', 'HEAD').decode(), gitlink=link.decode(),
                source=h.hexdigest(), lock=digest(ROOT / 'Cargo.lock'),
                platform=sys.platform, arch=platform.machine(), profile='dev')


def build(kind):
    spec = SPECS[kind]
    before = identity(kind)
    flags = [arg for name, (pkg, flag, _) in spec.items() for arg in ('-p', pkg, flag, name)]
    argv = ['cargo', 'build', '--locked', '--offline', '--message-format=json-render-diagnostics', *flags]
    bins, features = {}, {}
    with subprocess.Popen(argv, cwd=ROOT, stdout=subprocess.PIPE, text=True) as proc:
        for line in proc.stdout:
            item = json.loads(line)
            if item.get('reason') != 'compiler-artifact':
                continue
            name = item['target']['name']
            if 'zhuye-agent/' in item['manifest_path'].replace('\\', '/'):
                features[name] = sorted(item['features'])
            if name in spec and item.get('executable'):
                path = Path(item['executable']).resolve(strict=True)
                if path.name != name + ('.exe' if os.name == 'nt' else ''):
                    raise ValueError('产物名称与目标不一致')
                bins[name] = dict(path=str(path), sha256=digest(path), features=item['features'])
        if proc.wait() or set(bins) != set(spec) or before != identity(kind):
            raise ValueError('构建失败、缺少物料或构建期间源码变化')
    TARGET.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(dir=TARGET, mode='w', delete=False) as out:
        json.dump(dict(identity=before, binaries=bins, engine_features=features), out, sort_keys=True)
    os.replace(out.name, TARGET / f'{kind}.json')


def verify(kind):
    manifest = json.loads((TARGET / f'{kind}.json').read_text())
    if manifest['identity'] != identity(kind) or set(manifest['binaries']) != set(SPECS[kind]):
        raise ValueError('桌面构建身份已变化')
    env = {}
    for name, (_, _, var) in SPECS[kind].items():
        record = manifest['binaries'][name]
        path = Path(record['path'])
        if (not path.is_absolute() or path.is_symlink() or not os.access(path, os.X_OK)
                or os.environ.get(var, str(path)) != str(path) or digest(path) != record['sha256']):
            raise ValueError(f'{var} 路径、权限或摘要不一致')
        env[var] = str(path)
    if kind == 'gateway':
        fixtures = ROOT / 'zhuye-agent/tests/fixtures/plugins'
        for name in ('plugin-demo/bin/zhuye-demo-tool.wasm', 'plugin-demo/bin/zhuye-demo-hook.wasm',
                     'mock-binary-plugin/plugin.toml'):
            if not (fixtures / name).is_file() or not shutil.which('git'):
                raise ValueError('缺少测试夹具或 Git')
    return env


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('kind', choices=SPECS)
    parser.add_argument('--no-build', action='store_true')
    args = parser.parse_args()
    if not args.no_build:
        build(args.kind)
    print(json.dumps(verify(args.kind)))
