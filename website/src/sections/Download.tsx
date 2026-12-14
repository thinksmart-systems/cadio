import { createSignal } from 'solid-js'
import icon from '../../../crates/cadio-app/assets/cadio-icon.svg?url'
import workbench from '../../../docs/brand/model.png?url'
import { BETA_INSTALL, REPO_URL, t } from '../i18n'
import { releases, useBetaRelease } from '../release'
import { Arrow } from '../ui'

export function Download() {
  const beta = useBetaRelease()
  const [copied, setCopied] = createSignal(false)
  let command!: HTMLElement
  async function copy() {
    try {
      await navigator.clipboard.writeText(BETA_INSTALL.join(' '))
      setCopied(true)
      setTimeout(() => setCopied(false), 2300)
    } catch {
      window.getSelection()?.selectAllChildren(command)
    }
  }
  return <section class="padded download" id="download" aria-labelledby="download-title">
    <div class="download-view">
      <img src={workbench} loading="lazy" width="2880" height="1774" alt={t('The motor plate in the CADIO desktop app','CADIO 桌面应用中的电机安装板')}/>
      <p>{t('On the Start screen, open Motor plate and set the bore to 22.4 mm.', '在起始页打开「Motor plate」，将孔径改为 22.4 mm。')}</p>
    </div>
    <div class="download-options">
      <h2 id="download-title"><img src={icon} width="68" height="68" alt=""/>CADIO Beta</h2>
      <div class="download-meta">
        <a href={beta()?.notes ?? releases}>{beta()?.version ?? t('All releases','全部版本')} <Arrow/></a>
        <a href={REPO_URL+'/issues'}>{t('Feedback','反馈问题')} <Arrow/></a>
      </div>
      <a class="package" href={beta()?.mac ?? releases}><span>macOS<small>Apple Silicon</small></span>
        <b>{beta()?.mac ? 'ZIP' : 'GitHub'} <Arrow down={!!beta()?.mac}/></b></a>
      <a class="package" href={beta()?.linux ?? releases}><span>Linux<small>x86_64 · GTK 4.14+</small></span>
        <b>{beta()?.linux ? 'TAR.GZ' : 'GitHub'} <Arrow down={!!beta()?.linux}/></b></a>
      <div class="terminal">
        <div><strong>{t('Install the app and CLI', '安装桌面应用与 CLI')}</strong>
          <button onClick={copy} aria-live="polite">{copied()?t('Copied','已复制'):t('Copy command','复制命令')}</button>
        </div>
        <code ref={el=>{command=el}}>{BETA_INSTALL[0]} <span>{BETA_INSTALL[1]}</span></code>
        <div><a href={REPO_URL+'/blob/main/scripts/install.sh'}>{t('Inspect script','查看脚本')} <Arrow/></a><span>{t('Native installer','原生安装器')}</span></div>
      </div>
    </div>
  </section>
}
