import { createSignal, For } from 'solid-js'
import { SegmentedControl, SegmentedControlItem } from '@ui-sdk/solid/segmented-control'
import { INSTALL_SNIPPETS, MCP_SNIPPETS, REPO_URL, t } from '../i18n'
import { useReleaseVersion } from '../release'
import { Arrow } from '../ui'

const clients = {claude:'Claude Code',cursor:'Cursor',codex:'Codex CLI',antigravity:'Antigravity'}

export function Local() {
  const [client,setClient] = createSignal<keyof typeof clients>('claude')
  const [installMode,setInstallMode] = createSignal<keyof typeof INSTALL_SNIPPETS>('stable')
  const [copied,setCopied] = createSignal(false)
  const [desktop,setDesktop] = createSignal(true)
  const releaseVersion = useReleaseVersion()
  let setup!: HTMLDialogElement
  const installTabs = () => [
    ['stable', t('Install', '官方安装')],
    ['beta', t('Beta', '测试版')],
    ['source', t('From source', '源码构建')],
  ] as const
  const command = () => desktop()?INSTALL_SNIPPETS[installMode()]:MCP_SNIPPETS[client()]
  function show(local: boolean) {
    setDesktop(local)
    setCopied(false)
    setup.showModal()
  }
  async function copy() {
    try {
      await navigator.clipboard.writeText(command())
      setCopied(true)
    } catch { setup.querySelector('pre')?.focus() }
  }
  return <section class="padded local" id="architecture">
    <h2>{t('Run it locally.','在本地运行。')}</h2>
    <div class="links">
      <button onClick={()=>show(true)}><strong>{t('Desktop','桌面应用')}</strong><span>{t('Install on macOS (Apple Silicon) & Linux (x86_64), or build from source.','在 macOS (Apple Silicon) 与 Linux (x86_64) 一键安装，或从源码构建。')}</span><b>{t('Install','安装')}{releaseVersion() ? ` · ${releaseVersion()}` : ''} <Arrow/></b></button>
      <a href={REPO_URL+'/tree/main/crates/cadio-design'}><strong>Rust DSL</strong><span>{t('Define parts, features and rules in Rust.','用 Rust 定义零件、特征和规则。')}</span><b>{t('Explore the crate','查看源码')} <Arrow/></b></a>
      <a href={REPO_URL+'/tree/main/website/film'}><strong>{t('Agent project','智能体示例')}</strong><span>{t('Rebuild and test the plate from the film.','重建并测试影片中的安装板。')}</span><b>Rust + CLI <Arrow/></b></a>
      <button onClick={()=>show(false)}><strong>{t('Integrations','工具集成')}</strong><span>{t('Connect over MCP or a Unix socket.','通过 MCP 或 Unix 套接字连接。')}</span><b>{t('Agent guide','接入指南')} <Arrow/></b></button>
      <a href={REPO_URL+'/blob/main/docs/architecture.md'}><strong>{t('Open source','开源架构')}</strong><span>{t('Inspect the Rust B-Rep kernel, exchange and viewer.','查看 Rust B-Rep 内核、文件交换与查看器。')}</span><b>{t('Architecture','架构文档')} <Arrow/></b></a>
    </div>
    <dialog ref={el=>{setup=el}} aria-labelledby="setup-title">
      <header><h3 id="setup-title">{desktop()?t('Run it locally.','在本地运行。'):t('Connect an agent.','接入智能体。')}</h3>
        <button aria-label={t('Close','关闭')} onClick={()=>setup.close()}>×</button></header>
      <div hidden={!desktop()}>
        <SegmentedControl class="tabs" aria-label={t('Install method','安装方式')} value={installMode()} onValueChange={v=>{if(v)setInstallMode(v as keyof typeof INSTALL_SNIPPETS);setCopied(false)}}>
          <For each={installTabs()}>{([id,name])=><SegmentedControlItem value={id}>{name}</SegmentedControlItem>}</For>
        </SegmentedControl>
      </div>
      <div hidden={desktop()}>
        <SegmentedControl class="tabs" aria-label="MCP" value={client()} onValueChange={v=>{if(v)setClient(v as keyof typeof clients);setCopied(false)}}>
          <For each={Object.entries(clients)}>{([id,name])=><SegmentedControlItem value={id}>{name}</SegmentedControlItem>}</For>
        </SegmentedControl>
      </div>
      <pre tabindex="0">{command()}</pre>
      <div class="bar"><button class="btn solid" onClick={copy}>{copied()?t('Copied','已复制'):t('Copy','复制')}</button>
        <a href={REPO_URL+(desktop()?'#install':'/blob/main/docs/agent-workflow.md')}>{t('Read the guide','阅读指南')} <Arrow/></a></div>
    </dialog>
  </section>
}
