/** 独立窗口场景：由场景运行器为每次执行提供独立 HOME、工作区和应用进程。 */
import { afterAll, beforeAll, expect, it } from 'vitest';
import { Builder, By, Capabilities, until, Key, type WebDriver, type WebElement } from 'selenium-webdriver';
import { existsSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

const scenario = process.env.E2E_SCENARIO ?? '';
const workspace = process.env.E2E_WORKSPACE_DIR ?? '';
const results = process.env.E2E_SCREENSHOT_DIR ?? '';
const app = process.env.TAURI_APP_BIN ?? '';
const streamRelease = join(results, 'e2e-stream-release');
let driver: WebDriver;
const css = (id: string) => By.css(`[data-testid="${id}"]`);
const waitElement = (id: string, timeout = 30_000) => driver.wait(async () => {
  try { return (await driver.findElements(css(id)))[0] ?? false; }
  catch (error) {
    if ((error as Error).name === 'StaleElementReferenceError') return false;
    throw error;
  }
}, timeout) as Promise<WebElement>;
const logText = async () => {
  try {
    const logs = await driver.findElements(By.css('[role="log"]'));
    return logs.length ? await logs[0].getText() : '';
  } catch (error) {
    // 首条消息创建会话时聊天区会卸载并重建；下一次轮询重新获取。
    if ((error as Error).name === 'StaleElementReferenceError') return '';
    throw error;
  }
};
async function waitAbsent(id: string) {
  await driver.wait(async () => {
    try { return (await driver.findElements(css(id))).length === 0; }
    catch (error) {
      if ((error as Error).name === 'StaleElementReferenceError') return false;
      throw error;
    }
  }, 30_000);
}
const waitText = (text: string) => driver.wait(async () => (await logText()).includes(text), 60_000);
async function waitCompletedReply(text: string) {
  await waitText(text);
  await waitAbsent('composer-stop');
}
async function send(text: string) {
  const input = await driver.wait(until.elementLocated(By.css('[data-testid="composer-card"] textarea')), 30_000);
  await input.sendKeys(text);
  await (await waitElement('composer-send')).click();
}
async function approvalMode() {
  await (await waitElement('composer-permission-trigger')).click();
  await (await waitElement('composer-perm-auto')).click();
  await driver.wait(async () => (await (await waitElement('composer-permission-trigger')).getAttribute('data-mode')) === 'auto', 30_000);
}
async function selectSession(path: string) {
  const id = path.slice('/chat/'.length);
  const button = By.xpath(`//button[@data-testid="session-more-${id}"]/preceding-sibling::button[@aria-pressed]`);
  await (await driver.wait(until.elementLocated(button), 30_000)).click();
  await driver.wait(async () => new URL(await driver.getCurrentUrl()).pathname === path, 30_000);
}

beforeAll(async () => {
  if (!scenario || !workspace || !results || !app) throw new Error('场景运行器未提供必要环境');
  const caps = new Capabilities();
  caps.set('tauri:options', { application: app });
  caps.setBrowserName('wry');
  driver = await new Builder().usingServer(process.env.TAURI_DRIVER_URL ?? 'http://127.0.0.1:4444').withCapabilities(caps).build();
  await waitElement('harness-sidebar', 60_000);
  // 外层硬超时会直接终止客户端，先保留已打开的窗口截图作为诊断。
  await saveScreenshot(join(results, `window-${scenario}-ready.png`), 2_000);
}, 420_000);
async function bounded<T>(promise: Promise<T>, timeout: number): Promise<T> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  try {
    return await Promise.race([promise, new Promise<never>((_, reject) => {
      timer = setTimeout(() => reject(new Error('窗口驱动清理超时')), timeout);
    })]);
  } finally {
    if (timer) clearTimeout(timer);
  }
}
async function saveScreenshot(path: string, timeout: number) {
  try {
    const shot = await bounded(driver.takeScreenshot(), timeout);
    writeFileSync(path, Buffer.from(shot, 'base64'));
  } catch (error) {
    console.error(`截图不可用: ${(error as Error).message}`);
  }
}
afterAll(async () => {
  if (driver) {
    await saveScreenshot(join(results, `window-${scenario}.png`), 5_000);
    try {
      await bounded(driver.quit(), 10_000);
    } catch (error) {
      // 运行器随后会终止驱动进程组，避免窗口或 PTY 留存。
      console.error(`驱动正常退出失败: ${(error as Error).message}`);
    }
  }
}, 30_000);

it(scenario, async () => {
  switch (scenario) {
    case 'live-chat': {
      await send('请用一句话介绍你自己。');
      // assistant-copy 只在非流式且正文非空的助手消息上出现。
      await waitElement('assistant-copy', 180_000);
      await waitAbsent('composer-stop');
      expect(await logText()).toContain('请用一句话介绍你自己。');
      break;
    }
    case 'live-session': {
      const firstPrompt = '请用一句话介绍你自己。';
      const secondPrompt = '请用一句话描述天空的颜色。';
      await send(firstPrompt);
      await waitElement('assistant-copy', 180_000);
      await waitAbsent('composer-stop');
      const first = new URL(await driver.getCurrentUrl()).pathname;
      await (await waitElement('harness-new-chat')).click();
      await driver.wait(async () => new URL(await driver.getCurrentUrl()).pathname === '/chat', 30_000);
      await send(secondPrompt);
      await waitElement('assistant-copy', 180_000);
      await waitAbsent('composer-stop');
      expect(await logText()).toContain(secondPrompt);
      const second = new URL(await driver.getCurrentUrl()).pathname;
      expect(second).not.toBe(first);
      await (await waitElement('harness-refresh')).click();
      await selectSession(first);
      await waitText(firstPrompt);
      await waitElement('assistant-copy', 30_000);
      expect(await logText()).not.toContain(secondPrompt);
      break;
    }
    case 'chat': {
      rmSync(streamRelease, { force: true });
      await send('window-chat-stream-test');
      await waitText('window first chat fragment');
      await waitElement('composer-stop');
      const partial = await logText();
      expect(partial).toContain('window-chat-stream-test');
      expect(partial).not.toContain('window chat complete');
      writeFileSync(streamRelease, '');
      await waitCompletedReply('window first chat fragment window chat complete');
      break;
    }
    case 'approval-allow': {
      await approvalMode();
      await send('window-tool-write-test');
      const file = join(workspace, 'approved-tool.txt');
      await waitElement('session-approval', 60_000);
      expect(existsSync(file)).toBe(false);
      await (await waitElement('session-approval-allow')).click();
      await waitCompletedReply('window tool write verified');
      expect(readFileSync(file, 'utf8')).toBe('tool-write-marker');
      break;
    }
    case 'approval-deny': {
      await approvalMode();
      await send('window-tool-deny-test');
      const file = join(workspace, 'denied-tool.txt');
      await waitElement('session-approval', 60_000);
      expect(existsSync(file)).toBe(false);
      await (await waitElement('session-approval-deny')).click();
      await waitCompletedReply('window denial verified');
      expect(existsSync(file)).toBe(false);
      break;
    }
    case 'interrupt': {
      await send('window-interrupt-start-test');
      const stop = await waitElement('composer-stop');
      await driver.wait(() => readFileSync(join(results, 'e2e-mock-provider.log'), 'utf8').includes('window interrupt start received'), 30_000);
      await stop.click();
      await waitAbsent('composer-stop');
      expect(await logText()).not.toContain('window first turn should be interrupted');
      await send('window-interrupt-resume-test');
      await waitCompletedReply('window interrupt turn verified');
      expect(await logText()).not.toContain('window first turn should be interrupted');
      break;
    }
    case 'question': {
      await (await waitElement('composer-permission-trigger')).click();
      await (await waitElement('composer-perm-full_access')).click();
      await (await waitElement('confirm-dialog-confirm')).click();
      await waitAbsent('confirm-dialog-confirm');
      await send('window-question-chain-test');
      const dialog = await waitElement('session-question', 60_000);
      const click = async (text: string) => (await dialog.findElement(By.xpath(`.//button[contains(normalize-space(.), "${text}")]`))).click();
      await click('Pear');
      await (await waitElement('question-tab-1')).click();
      await click('Auth');
      await click('Cache');
      await dialog.findElement(By.css('input[aria-label="Other (optional) — Choose features?"]')).sendKeys('window-custom-answer');
      await dialog.findElement(By.xpath('.//button[contains(normalize-space(.), "Submit") or contains(normalize-space(.), "提交")]')).click();
      await waitCompletedReply('window question answer verified');
      break;
    }
    case 'session-switch': {
      await send('window-agent-chain-test');
      await waitCompletedReply('window second reply verified');
      const first = new URL(await driver.getCurrentUrl()).pathname;
      expect(first).toMatch(/^\/chat\/.+/);
      await (await waitElement('harness-new-chat')).click();
      await driver.wait(async () => new URL(await driver.getCurrentUrl()).pathname === '/chat', 30_000);
      await send('window-session-b-marker');
      await waitCompletedReply('window session b reply');
      const second = new URL(await driver.getCurrentUrl()).pathname;
      expect(second).not.toBe(first);
      await (await waitElement('harness-refresh')).click();
      await selectSession(first);
      await waitText('window-agent-chain-test');
      await waitText('window second reply verified');
      expect(await logText()).not.toContain('window-session-b-marker');
      await selectSession(second);
      await waitText('window-session-b-marker');
      await waitText('window session b reply');
      expect(await logText()).not.toContain('window-agent-chain-test');
      break;
    }
    case 'switch-running': {
      rmSync(streamRelease, { force: true });
      await send('window-switch-running-gated-test');
      await waitText('window streaming partial');
      const first = new URL(await driver.getCurrentUrl()).pathname;
      await waitElement('composer-stop');
      await (await waitElement('harness-new-chat')).click();
      await driver.wait(async () => new URL(await driver.getCurrentUrl()).pathname === '/chat', 30_000);
      await send('window-session-b-marker');
      await waitCompletedReply('window session b reply');
      expect(await logText()).not.toContain('window streaming partial');
      await (await waitElement('harness-refresh')).click();
      await selectSession(first);
      await waitText('window streaming partial');
      await waitElement('composer-stop');
      expect(await logText()).not.toContain('window streaming complete');
      writeFileSync(streamRelease, '');
      await waitCompletedReply('window streaming partial window streaming complete');
      break;
    }
    case 'switch-approval': {
      await approvalMode();
      await send('window-tool-write-test');
      await waitElement('session-approval', 60_000);
      const first = new URL(await driver.getCurrentUrl()).pathname;
      await (await waitElement('harness-new-chat')).click();
      await driver.wait(async () => new URL(await driver.getCurrentUrl()).pathname === '/chat', 30_000);
      await send('window-session-b-marker');
      await waitCompletedReply('window session b reply');
      await waitAbsent('session-approval');
      await (await waitElement('harness-refresh')).click();
      await selectSession(first);
      await waitElement('session-approval', 60_000);
      expect(existsSync(join(workspace, 'approved-tool.txt'))).toBe(false);
      await (await waitElement('session-approval-allow')).click();
      await waitCompletedReply('window tool write verified');
      expect(readFileSync(join(workspace, 'approved-tool.txt'), 'utf8')).toBe('tool-write-marker');
      break;
    }
    case 'terminal': {
      await driver.get(new URL('/terminal', await driver.getCurrentUrl()).toString());
      const input = await waitElement('terminal-input');
      await input.sendKeys('echo runtime-output-verified', Key.ENTER);
      const output = await driver.wait(until.elementLocated(By.css('[data-testid="terminal-root"] [data-stream="stdout"]')), 30_000);
      await driver.wait(async () => (await output.getText()).includes('runtime-output-verified'), 30_000);
      const meta = await waitElement('terminal-meta');
      await driver.wait(async () => /(?:exit|退出码)\s+0\b/.test(await meta.getText()), 30_000);
      break;
    }
    case 'file-edit': {
      writeFileSync(join(workspace, 'runtime-probe.txt'), 'fixture-before');
      await driver.get(new URL('/files', await driver.getCurrentUrl()).toString());
      await (await waitElement('file-row-runtime-probe.txt')).click();
      const editor = await driver.wait(until.elementLocated(By.css('[data-testid="cm-editor"] .cm-content[contenteditable="true"]')), 30_000);
      await driver.wait(async () => (await editor.getText()).includes('fixture-before'), 30_000);
      await editor.click();
      await driver.actions().keyDown(Key.CONTROL).sendKeys('a').keyUp(Key.CONTROL).sendKeys('fixture-after').perform();
      const save = await waitElement('files-save');
      await driver.wait(async () => save.isEnabled(), 10_000);
      await save.click();
      await driver.wait(() => readFileSync(join(workspace, 'runtime-probe.txt'), 'utf8') === 'fixture-after', 30_000);
      await driver.wait(async () => !(await save.isEnabled()), 10_000);
      break;
    }
    case 'shortcuts':
    case 'shortcuts-macos': {
      // 快捷键 E2E：按 → 断言 → 再按复原,保持默认布局。
      // - `shortcuts`：webview 层快捷键(WebDriver 路径,Ctrl/meta 皆可 ——
      //   webview 监听 metaKey || ctrlKey);
      // - `shortcuts-macos`：同名场景,macOS 真窗口由 AX 驱动
      //   (macos_agent_scenario.sh)另跑原生菜单/组合键;WebDriver 下先
      //   跑同一组 webview 断言兜底。
      // 每步打 step 标记:CI 日志定位第一个失败的键位(WebKitGTK 的
      // actions 组合键传递、⌘I 开→关方向等产品/平台差异靠它区分)。
      // 前置:窗口 ≥1280 宽 —— 窄窗下 ⌘I 开 dock 会触发
      // useResponsiveShell 的窄窗自动折叠(开→同帧收回,表现为「未翻转」;
      // 实测 800px 窗口 dock 一开 main 就低于 520px 阈值)。
      await driver.manage().window().setRect({ width: 1280, height: 900 });
      const mod = process.platform === 'darwin' ? Key.COMMAND : Key.CONTROL;
      const combo = async (keyText: string) => {
        await driver.actions().keyDown(mod).sendKeys(keyText).keyUp(mod).perform();
      };
      const step = (name: string) => console.log(`[shortcuts] step: ${name}`);
      // ⌘K 命令面板:开 → 断言 → Esc 关。
      step('cmd-k open');
      await combo('k');
      await waitElement('command-palette');
      step('cmd-k close');
      await driver.actions().sendKeys(Key.ESCAPE).perform();
      await waitAbsent('command-palette');
      // ⌘I dock 开合：dock DOM 常驻，收起态由 `.app.no-inspector` + `visibility: hidden` 驱动，
      // 不能只用 `findElements(tabbar).length > 0`（始终为真），须断言布局类与真实可见性；
      // 同时往返两次 ⌘I 验证「关→开」与「开→关」双向有效。
      step('cmd-i toggle');
      const appEl = css('harness-app');
      const tabbar = css('harness-dock-tabbar');
      const dockVisible = async () => {
        const apps = await driver.findElements(appEl);
        const bars = await driver.findElements(tabbar);
        if (apps.length === 0 || bars.length === 0) return false;
        const cls = (await apps[0].getAttribute('class')) ?? '';
        if (cls.split(/\s+/).includes('no-inspector')) return false;
        return bars[0].isDisplayed();
      };
      const initialOpen = await dockVisible();
      const dispatchModI = () => driver.executeScript(
        `window.dispatchEvent(new KeyboardEvent('keydown', { key: 'i', ${process.platform === 'darwin' ? 'metaKey' : 'ctrlKey'}: true, bubbles: true }));`,
      );
      const toggleDock = async (expectedOpen: boolean, tag: string) => {
        const paths: string[] = [];
        for (let attempt = 0; attempt < 2; attempt++) {
          await combo('i');
          try {
            await driver.wait(async () => (await dockVisible()) === expectedOpen, 10_000);
            paths.push(`actions-attempt-${attempt + 1}`);
            step(`${tag} open=${expectedOpen} via=${paths.join('+')}`);
            return paths.at(-1)!;
          } catch { /* 再按一次 */ }
        }
        step(`${tag} dispatch fallback`);
        await dispatchModI();
        await driver.wait(async () => (await dockVisible()) === expectedOpen, 10_000);
        paths.push('executeScript');
        step(`${tag} open=${expectedOpen} via=${paths.join('+')}`);
        return 'executeScript';
      };
      await toggleDock(!initialOpen, 'cmd-i-first');
      await toggleDock(initialOpen, 'cmd-i-restore');
      // ⌘` 终端面板:开 → 断言 → 再按复原。
      step('cmd-grave open');
      await combo('`');
      await waitElement('terminal-root');
      step('cmd-grave close');
      await combo('`');
      await waitAbsent('terminal-root');
      // ⌘, 设置弹窗(原生菜单 accelerator;依赖 menu-settings 前端消费)。
      step('cmd-comma open');
      await combo(',');
      await waitElement('settings-page');
      step('cmd-comma close');
      await driver.actions().sendKeys(Key.ESCAPE).perform();
      await waitAbsent('settings-page');
      break;
    }
    default: throw new Error(`未知窗口场景: ${scenario}`);
  }
}, 420_000);
