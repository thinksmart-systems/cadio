import { createSignal } from 'solid-js'
import { SegmentedControl, SegmentedControlItem } from '@ui-sdk/solid/segmented-control'
import icon from '../../../crates/cadio-app/assets/cadio-icon.svg?url'
import workbench from '../../../docs/brand/model.png?url'
import { INSTALL_COMMANDS, REPO_URL, t } from '../i18n'
import { releases, useReleases, type ReleaseChannel } from '../release'
import { Arrow } from '../ui'

type InstallShell = 'unix' | 'windows'

export function Download() {
  const feeds = useReleases()
  const [channel, setChannel] = createSignal<ReleaseChannel>('stable')
  const [shell, setShell] = createSignal<InstallShell>('unix')
  const [copied, setCopied] = createSignal(false)
  let command!: HTMLElement
  let copiedTimer: ReturnType<typeof setTimeout> | undefined

  const current = () => feeds()[channel()]
  const installCmd = () => INSTALL_COMMANDS[channel()][shell()]
  const scriptPath = () => (shell() === 'windows' ? 'scripts/install.ps1' : 'scripts/install.sh')

  function clearCopied() {
    if (copiedTimer !== undefined) {
      clearTimeout(copiedTimer)
      copiedTimer = undefined
    }
    setCopied(false)
  }

  async function copy() {
    try {
      await navigator.clipboard.writeText(installCmd().join(' '))
      clearCopied()
      setCopied(true)
      copiedTimer = setTimeout(() => {
        setCopied(false)
        copiedTimer = undefined
      }, 2300)
    } catch {
      window.getSelection()?.selectAllChildren(command)
    }
  }

  return <section class="padded download" id="download" aria-labelledby="download-title">
    <div class="download-view">
      <img src={workbench} loading="lazy" width="2880" height="1774" alt={t('The motor plate in the CADIO desktop app','CADIO 桌面应用中的电机安装板')}/>
      <p>{t('On the Start screen, open Motor plate and set the bore to 22.4 mm.', '在起始页打开「Motor plate」，将孔径改为 22.4\u00a0mm。')}</p>
    </div>
    <div class="download-options">
      <h2 id="download-title"><img src={icon} width="68" height="68" alt=""/>CADIO</h2>
      <SegmentedControl
        class="tabs download-channels"
        aria-label={t('Release channel', '发布通道')}
        value={channel()}
        onValueChange={v => {
          if (v === 'stable' || v === 'beta') {
            setChannel(v)
            clearCopied()
          }
        }}
      >
        <SegmentedControlItem value="stable">{t('Stable', '稳定版')}</SegmentedControlItem>
        <SegmentedControlItem value="beta">{t('Beta', '测试版')}</SegmentedControlItem>
      </SegmentedControl>
      <div class="download-meta">
        <a href={current()?.notes ?? releases}>{current()?.version ?? t('All releases','全部版本')} <Arrow/></a>
        <a href={REPO_URL+'/issues'}>{t('Feedback','反馈问题')} <Arrow/></a>
      </div>
      <a class="package" href={current()?.mac ?? releases}><span>macOS<small>Apple Silicon</small></span>
        <b>{current()?.mac ? 'ZIP' : 'GitHub'} <Arrow down={!!current()?.mac}/></b></a>
      <a class="package" href={current()?.linux ?? releases}><span>Linux<small>x86_64 · GTK 4.14+</small></span>
        <b>{current()?.linux ? 'TAR.GZ' : 'GitHub'} <Arrow down={!!current()?.linux}/></b></a>
      <a class="package" href={current()?.windows ?? releases}><span>Windows<small>x86_64</small></span>
        <b>{current()?.windows ? 'ZIP' : 'GitHub'} <Arrow down={!!current()?.windows}/></b></a>
      <div class="terminal">
        <div class="terminal-bar"><strong>{t('Install the app and CLI', '安装桌面应用与 CLI')}</strong>
          <button onClick={copy} aria-live="polite">{copied()?t('Copied','已复制'):t('Copy command','复制命令')}</button>
        </div>
        <SegmentedControl
          class="tabs terminal-tabs"
          aria-label={t('Installer platform', '安装脚本平台')}
          value={shell()}
          onValueChange={v => {
            if (v === 'unix' || v === 'windows') {
              setShell(v)
              clearCopied()
            }
          }}
        >
          <SegmentedControlItem value="unix">macOS / Linux</SegmentedControlItem>
          <SegmentedControlItem value="windows">Windows</SegmentedControlItem>
        </SegmentedControl>
        <code ref={el=>{command=el}}>{installCmd()[0]} <span>{installCmd()[1]}</span></code>
        <div class="terminal-bar"><a href={REPO_URL+'/blob/main/'+scriptPath()}>{t('Inspect script','查看脚本')} <Arrow/></a><span>{t('Native installer','原生安装器')}</span></div>
      </div>
    </div>
  </section>
}
