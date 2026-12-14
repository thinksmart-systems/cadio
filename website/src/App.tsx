import { createSignal, For } from 'solid-js'
import { REPO_URL, t, toggleLocale } from './i18n'
import { Fit } from './sections/Fit'
import { Model, type Mode } from './sections/Model'
import { Workbench } from './sections/Workbench'
import { Local } from './sections/Local'
import { Arrow, Wordmark } from './ui'
import { Film, films } from './sections/Film'

export function App(props: {filmPage?: boolean}) {
  const [sample, setSample] = createSignal(224)
  const [mode, setMode] = createSignal<Mode>('rust')
  let play!: (index: number)=>void
  let open!: (value: number)=>void
  const player = () => <>
    <Film page={props.filmPage} register={handler=>{play=handler}} tryModel={()=>open(210)}/>
    <Workbench register={handler=>{open=handler}}/>
  </>
  if (props.filmPage) return player()
  return <>
    <nav aria-label={t('Primary','主导航')}>
      <a class="logo" href="#home"><Wordmark/></a>
      <a href="#model" onClick={()=>setMode('rust')}>Rust DSL</a>
      <a href="#fit">{t('Agents','智能体')}</a>
      <a href="#films">{t('Films','影片')}</a>
      <a href={REPO_URL}>GitHub <Arrow/></a>
      <button class="language" onClick={toggleLocale}>{t('中文','EN')}</button>
      <button class="btn solid" onClick={()=>open(210)}>{t('Try the model','试用模型')} <Arrow/></button>
    </nav>
    <main id="home">
      <section class="hero">
        <a class="subject" href="#model" onClick={()=>{setSample(224);setMode('rust')}} aria-label={t('Inspect the 22.4 mm bore','查看 22.4 mm 的中心孔')}>
          <img src="/Hero.jpg" alt={t('Motor and plate with the bore highlighted','电机和安装板，中心孔已高亮')} width="2400" height="1350"/>
          <span>Ø22.4 <Arrow down/></span>
        </a>
        <div class="copy">
          <h1><strong>{t('3D CAD','三维 CAD')}</strong> <span>{t('for people','人与智能体')}</span> <span>{t('and agents.','协同建模。')}</span></h1>
          <p>{t('Model visually or in Rust. Agents edit the same part in code and test the fit with the CADIO CLI. ', '用图形界面或 Rust 建模。智能体直接修改 Rust 设计源码，用 CADIO CLI 验证结果。')}<span>{t('Review changes in Git.', '在 Git 中审阅变更。')}</span></p>
          <div class="hero-actions">
            <a class="btn solid" href="#model" onClick={()=>setMode('rust')}>{t('Explore the model','探索模型')} <Arrow down/></a>
            <a class="play" href="/film" onClick={e=>{
              if (e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return
              e.preventDefault()
              play(0)
            }}>{t('Watch the film','观看影片')} <time datetime="PT25S">0:25</time></a>
          </div>
        </div>
      </section>
      <div class="rail"><span>01 <i>/</i> {t('Motor plate','电机安装板')}</span><span>Ø21.0 → Ø22.4 mm</span><span>Rust DSL <i>/</i> CLI <i>/</i> Apache 2.0</span></div>
      <Model sample={sample()} setSample={setSample} mode={mode()} setMode={setMode} open={k=>open(k)}/>
      <Fit/>
      <Local/>
      <section class="padded films" id="films">
        <h2>{t('Films','影片')}</h2>
        <For each={films}>{(item,index)=>
          <button onClick={()=>play(index())}>
            <img loading="lazy" src={item.poster} alt="" width="1920" height="1080"/>
            <span class="play">{item.title()}</span><time datetime={'PT'+item.length+'S'}>0:{item.length}</time>
          </button>
        }</For>
      </section>
    </main>
    <footer>
      <a href="#home" class="logo"><Wordmark/></a>
      <a href={REPO_URL}>GitHub <Arrow/></a>
      <a href={REPO_URL+'/blob/main/docs/product/roadmap.md'} id="roadmap">{t('Roadmap','路线图')} <Arrow/></a>
      <button onClick={()=>open(sample())}>{t('Workbench','工作台')} <Arrow/></button>
      <a href="#home">{t('Top','顶部')} ↑</a>
    </footer>
    {player()}
  </>
}
