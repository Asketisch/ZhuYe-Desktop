/**
 * RemoteView —— 远程设备设置分区（v2.1 重排版）。
 *
 * 原布局六张卡平铺、字段挤在一行,读起来是一坨。重排口径：
 * - **四张主题卡**：iOS 设备接入 / 网络接入(Tailscale) / SSH 远程开发 /
 *   状态与诊断(状态服务器 + 传输状态 + daemon 提示)。
 * - **SSH 卡内分行卡**：连接参数逐行「标签 + 控件」,补齐此前只在草稿里
 *   存在却没露面的 `port` / `user` 字段;活跃会话与已保存主机各自成小节。
 *
 * 视觉沿用设置页套件(`kit.*`);本页私有样式走 `RemoteView.module.css`。
 */
import { Loader2, PlugZap, RefreshCw, Save, Terminal, Trash2, Wifi, X } from 'lucide-react';
import type { RemoteConfigDraft, RemoteViewProps } from '@/contracts/connect/remote';
import { PageShell } from '@/render/harness/shell/PageShell';
import { Spinner } from '@/render/harness/design-system/Spinner';
import kit from '@/render/harness/settings/SettingsPage.module.css';
import s from './RemoteView.module.css';

/** 分区卡（套件行卡 + 内边距画框）。 */
function Section({ testId, children }: { testId: string; children: React.ReactNode }) {
  return <section className={`${kit.card} ${kit.panelPad}`} data-testid={testId}>{children}</section>;
}

/** 分区头：标题 + 提示 + 右侧动作。 */
function SectionHead({ title, hint, children }: { title: string; hint: string; children?: React.ReactNode }) {
  return (
    <div className={kit.titleRow}>
      <div style={{ minWidth: 0, flex: 1 }}>
        <div className={kit.rowLabel}>{title}</div>
        <div className={kit.resDesc}>{hint}</div>
      </div>
      {children}
    </div>
  );
}

/** 卡内小节标题（分组用）。 */
function SubHead({ title }: { title: string }) {
  return <h3 className={kit.subHead}>{title}</h3>;
}

/** 行卡：左标签、右控件（SSH 连接参数用）。 */
function FieldRow({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <div className={s.fieldRow}>
      <span className={s.fieldLabel}>{label}</span>
      <span className={s.fieldControl}>{children}</span>
    </div>
  );
}

export function RemoteView({ t, ctrl, copyOk, onCopyPreview }: RemoteViewProps) {
  return (
    <PageShell
      icon={Wifi}
      title={t('remote.title')}
      subtitle={t('remote.subtitle')}
      width="lg"
      actions={
        <button
          type="button"
          className={kit.btn}
          onClick={ctrl.refetch}
          data-testid="remote-refresh"
        >
          <RefreshCw size={12} strokeWidth={1.5} aria-hidden /> {t('common.refresh')}
        </button>
      }
    >
      {/* ① iOS 设备接入 */}
      <Section testId="remote-config-card">
        <SectionHead title={t('remote.group.ios')} hint={t('remote.iosHint')}>
          <span className={kit.badge} data-fg={ctrl.config?.isReady || undefined}>
            {ctrl.config?.isReady ? t('remote.ready') : t('remote.notConfigured')}
          </span>
          <button
            type="button"
            className={`${kit.btn} ${kit.outline}`}
            onClick={ctrl.toggleShowForm}
            data-testid="remote-edit-btn"
          >
            {ctrl.showForm ? <X size={12} strokeWidth={1.5} aria-hidden /> : <Save size={12} strokeWidth={1.5} aria-hidden />}
            {' '}
            {ctrl.showForm ? t('common.cancel') : ctrl.config?.isReady ? t('remote.edit') : t('remote.configure')}
          </button>
        </SectionHead>

        {ctrl.config && !ctrl.showForm && (
          <dl className={s.configList} data-testid="remote-config-display">
            <div className={s.configRow}>
              <dt>{t('remote.endpoint')}</dt>
              <dd>{ctrl.config.endpoint || t('remote.emptyValue')}</dd>
            </div>
            <div className={s.configRow}>
              <dt>{t('remote.host')}</dt>
              <dd>{ctrl.config.host || t('remote.emptyValue')}</dd>
            </div>
            <div className={s.configRow}>
              <dt>{t('remote.port')}</dt>
              <dd>{ctrl.config.port}</dd>
            </div>
            <div className={s.configRow}>
              <dt>{t('remote.authToken')}</dt>
              <dd>{ctrl.config.authToken ? `${ctrl.config.authToken.slice(0, 4)}…` : t('remote.notSet')}</dd>
            </div>
            <div className={s.configRow}>
              <dt>{t('remote.autoConnect')}</dt>
              <dd>{ctrl.config.autoConnect ? t('remote.yes') : t('remote.no')}</dd>
            </div>
          </dl>
        )}

        {ctrl.showForm && (
          <form
            className={s.form}
            data-testid="remote-config-form"
            onSubmit={(e) => {
              e.preventDefault();
              void ctrl.save();
            }}
          >
            <label className={s.field}>
              {t('remote.host')}
              <input
                className={s.input}
                value={ctrl.draft.host}
                onChange={(e) => ctrl.patchDraft({ host: e.target.value } as Partial<RemoteConfigDraft>)}
                placeholder={t('remote.hostPlaceholder')}
                data-testid="remote-form-host"
              />
            </label>
            <label className={s.field}>
              {t('remote.port')}
              <input
                className={s.input}
                type="number"
                value={ctrl.draft.port}
                onChange={(e) =>
                  ctrl.patchDraft({ port: Number(e.target.value) || 4732 })
                }
                data-testid="remote-form-port"
              />
            </label>
            <label className={s.field}>
              {t('remote.authToken')}
              <input
                className={s.input}
                type="password"
                value={ctrl.draft.authToken}
                onChange={(e) => ctrl.patchDraft({ authToken: e.target.value })}
                placeholder={t('remote.tokenPlaceholder')}
                data-testid="remote-form-token"
              />
            </label>
            <label className={s.checkboxField}>
              <input
                type="checkbox"
                checked={ctrl.draft.autoConnect}
                onChange={(e) => ctrl.patchDraft({ autoConnect: e.target.checked })}
                data-testid="remote-form-auto-connect"
              />{' '}
              {t('remote.autoConnectLabel')}
            </label>
            <div className={kit.toolbar}>
              <span className={kit.grow} />
              <button
                type="button"
                className={`${kit.btn} ${kit.ghost}`}
                onClick={ctrl.toggleShowForm}
                data-testid="remote-form-cancel"
              >
                {t('common.cancel')}
              </button>
              <button
                type="submit"
                className={`${kit.btn} ${kit.primary}`}
                disabled={ctrl.isMutating}
                data-testid="remote-form-submit"
              >
                {ctrl.isMutating ? <Loader2 size={12} className={s.spin} /> : <Save size={12} strokeWidth={1.5} aria-hidden />}
                {' '}{t('common.save')}
              </button>
            </div>
          </form>
        )}
      </Section>

      {/* ② 网络接入（Tailscale） */}
      <Section testId="remote-tailscale-card">
        <SectionHead title={t('remote.group.network')} hint={t('remote.tailscaleHint')}>
          <span className={kit.badge} data-fg={Boolean(ctrl.tailscale?.running) || undefined}>
            {ctrl.tailscale?.installed ? (ctrl.tailscale.running ? t('remote.running') : t('remote.installed')) : t('remote.notInstalled')}
          </span>
        </SectionHead>

        {ctrl.tailscale && (
          <dl className={s.configList}>
            <div className={s.configRow}>
              <dt>{t('remote.suggestedHost')}</dt>
              <dd>{ctrl.tailscale.suggestedRemoteHost || t('remote.noDnsOrIp')}</dd>
            </div>
            {ctrl.tailscale.dnsName && (
              <div className={s.configRow}>
                <dt>{t('remote.dns')}</dt>
                <dd>{ctrl.tailscale.dnsName}</dd>
              </div>
            )}
            {ctrl.tailscale.tailnetName && (
              <div className={s.configRow}>
                <dt>{t('remote.tailnet')}</dt>
                <dd>{ctrl.tailscale.tailnetName}</dd>
              </div>
            )}
            {ctrl.tailscale.ipv4.length > 0 && (
              <div className={s.configRow}>
                <dt>{t('remote.ipv4')}</dt>
                <dd>{ctrl.tailscale.ipv4.join(', ')}</dd>
              </div>
            )}
            {ctrl.tailscale.message && (
              <div className={s.configRow}>
                <dt>{t('remote.message')}</dt>
                <dd>{ctrl.tailscale.message}</dd>
              </div>
            )}
          </dl>
        )}
      </Section>

      {/* ③ SSH 远程开发(state/remote.rs 会话层接缝) */}
      <Section testId="remote-ssh-card">
        <SectionHead title={t('remote.group.ssh')} hint={t('remote.ssh.hint')}>
          <span className={kit.badge} data-fg={ctrl.sshSessions.length > 0 || undefined} data-testid="remote-ssh-badge">
            {t('remote.ssh.sessionCount', { count: ctrl.sshSessions.length })}
          </span>
        </SectionHead>

        {/* 连接参数：逐行「标签 + 控件」 */}
        <SubHead title={t('remote.ssh.formTitle')} />
        <div className={s.sshFields} data-testid="remote-ssh-form">
          <FieldRow label={t('remote.ssh.fieldName')}>
            <input
              className={s.sshInput}
              placeholder={t('remote.ssh.namePlaceholder')}
              value={ctrl.sshConnectForm.name}
              onChange={(e) => ctrl.patchSshConnectForm({ name: e.target.value })}
              data-testid="remote-ssh-name"
            />
          </FieldRow>
          <FieldRow label={t('remote.ssh.fieldHost')}>
            <input
              className={s.sshInput}
              placeholder={t('remote.ssh.hostPlaceholder')}
              value={ctrl.sshConnectForm.host}
              onChange={(e) => ctrl.patchSshConnectForm({ host: e.target.value })}
              data-testid="remote-ssh-host"
            />
          </FieldRow>
          <FieldRow label={t('remote.ssh.fieldUser')}>
            <input
              className={s.sshInput}
              placeholder={t('remote.ssh.userPlaceholder')}
              value={ctrl.sshConnectForm.user}
              onChange={(e) => ctrl.patchSshConnectForm({ user: e.target.value })}
              data-testid="remote-ssh-user"
            />
          </FieldRow>
          <FieldRow label={t('remote.ssh.fieldPort')}>
            <input
              className={s.sshInput}
              type="number"
              placeholder={t('remote.ssh.portPlaceholder')}
              value={ctrl.sshConnectForm.port ?? ''}
              onChange={(e) =>
                ctrl.patchSshConnectForm({ port: e.target.value ? Number(e.target.value) : null })
              }
              data-testid="remote-ssh-port"
            />
          </FieldRow>
          <FieldRow label={t('remote.ssh.fieldCwd')}>
            <input
              className={s.sshInput}
              placeholder={t('remote.ssh.cwdPlaceholder')}
              value={ctrl.sshConnectForm.cwd}
              onChange={(e) => ctrl.patchSshConnectForm({ cwd: e.target.value })}
              data-testid="remote-ssh-cwd"
            />
          </FieldRow>
        </div>
        <div className={kit.toolbar}>
          <button type="button" className={`${kit.btn} ${kit.primary}`} disabled={ctrl.sshBusy || !ctrl.sshConnectForm.name || !ctrl.sshConnectForm.cwd} onClick={() => void ctrl.sshConnect()} data-testid="remote-ssh-connect">
            {ctrl.sshBusy ? <Loader2 size={12} className={s.spin} /> : <PlugZap size={12} strokeWidth={1.5} aria-hidden />}
            {t('remote.ssh.connect')}
          </button>
          <button type="button" className={`${kit.btn} ${kit.ghost}`} disabled={!ctrl.sshConnectForm.host} onClick={() => void ctrl.sshTest()} data-testid="remote-ssh-test">
            {ctrl.sshTesting ? <Loader2 size={12} className={s.spin} /> : null}
            {t('remote.ssh.test')}
          </button>
          <button type="button" className={`${kit.btn} ${kit.ghost}`} disabled={ctrl.sshBooting || !ctrl.sshConnectForm.name} onClick={() => void ctrl.sshBootstrap()} data-testid="remote-ssh-bootstrap">
            {ctrl.sshBooting ? <Loader2 size={12} className={s.spin} /> : null}
            {t('remote.ssh.bootstrap')}
          </button>
          <button type="button" className={`${kit.btn} ${kit.ghost}`} disabled={!ctrl.sshConnectForm.name || !ctrl.sshConnectForm.host} onClick={() => void ctrl.sshSaveHost()} data-testid="remote-ssh-save">
            <Save size={12} strokeWidth={1.5} aria-hidden />
            {t('remote.ssh.saveHost')}
          </button>
        </div>
        <p className={s.statusMsg}>{t('remote.ssh.prereq')}</p>

        {/* 已保存主机 */}
        {ctrl.sshHosts.length > 0 && (
          <>
            <SubHead title={t('remote.ssh.hostsTitle')} />
            <ul className={s.sshSessionList} data-testid="remote-ssh-hosts">
              {ctrl.sshHosts.map((host) => (
                <li key={host.name} className={s.sshSessionRow}>
                  <span className={s.sshSessionHost}>{host.name}</span>
                  <span className={s.sshSessionCwd}>
                    {host.user ? `${host.user}@` : ''}
                    {host.host}
                    {host.port !== 22 ? `:${host.port}` : ''}
                  </span>
                  <span className={s.spacer} />
                  <button type="button" className={`${kit.btn} ${kit.ghost}`} onClick={() => ctrl.patchSshConnectForm({ name: host.name, host: host.host, port: host.port, user: host.user ?? '' })} data-testid={`remote-ssh-fill-${host.name}`}>
                    {t('remote.ssh.fill')}
                  </button>
                  <button type="button" className={`${kit.btn} ${kit.destructive} ${kit.iconOnly}`} onClick={() => void ctrl.sshRemoveHost(host.name)} aria-label={t('agents.delete')} data-testid={`remote-ssh-remove-${host.name}`}>
                    <Trash2 strokeWidth={1.5} aria-hidden />
                  </button>
                </li>
              ))}
            </ul>
          </>
        )}

        {/* 活跃会话 */}
        {ctrl.sshSessions.length > 0 && (
          <>
            <SubHead title={t('remote.ssh.sessionsTitle')} />
            <ul className={s.sshSessionList} data-testid="remote-ssh-sessions">
              {ctrl.sshSessions.map((session) => (
                <li key={session.sid} className={s.sshSessionRow}>
                  <Terminal size={13} strokeWidth={1.5} aria-hidden />
                  <span className={s.sshSessionHost}>{session.host}</span>
                  <span className={s.sshSessionCwd}>{session.cwd}</span>
                  {session.isForeground && (
                    <span className={kit.badge} data-fg>{t('remote.ssh.foreground')}</span>
                  )}
                  <span className={s.spacer} />
                  <button type="button" className={`${kit.btn} ${kit.destructive}`} onClick={() => void ctrl.sshDisconnect(session.sid)} data-testid={`remote-ssh-disconnect-${session.sid}`}>
                    <Trash2 size={12} strokeWidth={1.5} aria-hidden />
                    {t('remote.ssh.disconnect')}
                  </button>
                </li>
              ))}
            </ul>
          </>
        )}
      </Section>

      {/* ④ 状态与诊断：状态服务器 + 传输状态 + daemon 提示 */}
      <Section testId="remote-status-card">
        <SectionHead title={t('remote.group.diagnostics')} hint={t('remote.statusServerDesc')}>
          <span className={kit.badge} data-fg={ctrl.statusServerPort != null || undefined} data-testid="remote-status-server-badge">
            {ctrl.statusServerPort != null
              ? t('remote.statusServerRunning', { port: ctrl.statusServerPort })
              : t('remote.statusServerOff')}
          </span>
        </SectionHead>

        <div className={kit.toolbar}>
          <button
            type="button"
            className={`${kit.btn} ${kit.primary}`}
            disabled={ctrl.serverBusy || ctrl.statusServerPort != null}
            onClick={() => void ctrl.startServer(4732)}
            data-testid="remote-status-server-start"
          >
            {t('remote.statusServerStart')}
          </button>
          <button
            type="button"
            className={`${kit.btn} ${kit.ghost}`}
            disabled={ctrl.serverBusy || ctrl.statusServerPort == null}
            onClick={() => void ctrl.stopServer()}
            data-testid="remote-status-server-stop"
          >
            {t('remote.statusServerStop')}
          </button>
        </div>
        <p className={s.statusMsg}>{t('remote.statusServerHint')}</p>

        {/* 传输状态 */}
        <div className={s.statusBlock}>
          <span className={kit.badge} data-fg={ctrl.status?.state === 'connected' || undefined}>
            {ctrl.status?.state ?? t('remote.unknown')}
          </span>
          {ctrl.status?.message && (
            <p className={s.statusMsg}>{ctrl.status.message}</p>
          )}
        </div>

        {/* Daemon 提示（复制远端启动命令） */}
        <SubHead title={t('remote.daemonHintTitle')} />
        <p className={s.statusMsg}>{t('remote.daemonHintDesc')}</p>
        {ctrl.previewCmd ? (
          <pre className={s.codeBlock} data-testid="remote-preview-text">{ctrl.previewCmd}</pre>
        ) : ctrl.loading ? (
          <div className={kit.emptyBox}>
            <Spinner size={16} />
          </div>
        ) : (
          <div className={kit.emptyBox}>{t('remote.previewUnavailable')} —— {t('remote.previewUnavailableDesc')}</div>
        )}
        <div className={kit.toolbar}>
          <button
            type="button"
            className={`${kit.btn} ${kit.outline}`}
            onClick={onCopyPreview}
            disabled={!ctrl.previewCmd}
            data-testid="remote-copy-preview"
          >
            {copyOk ? t('common.copied') : t('common.copy')}
          </button>
        </div>
      </Section>
    </PageShell>
  );
}
