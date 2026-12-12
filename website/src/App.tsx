import { createSignal, For } from 'solid-js'
import { REPO_URL, t, toggleLocale } from './i18n'
import { Fit } from './sections/Fit'
import { Model, type Mode } from './sections/Model'
import { Workbench } from './sections/PlateWorkbench'
import { Local } from './sections/Local'
import { Arrow, Wordmark } from './ui'

const films = [
  {file:'Bore', poster:'TVC', length:24, title:()=>t('Will it fit?', '装得上吗？')},
  {file:'Plate', poster:'Demo', length:36, title:()=>t('Review a change', '审阅一次变更')},
]

export function App() {
  const [sample, setSample] = createSignal(224)
  const [mode, setMode] = createSignal<Mode>('rust')
  const [film, setFilm] = createSignal(0)
  let open!: (value: number)=>void
  let dialog!: HTMLDialogElement, movie!: HTMLVideoElement
  function play(index: number) {
    setFilm(index)
    dialog.showModal()
    movie.src = '/films/'+films[index].file+'.mp4'
    movie.play().catch(()=>{ /* Native controls remain available. */ })
  }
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
          <p>{t('Model visually or in Rust. Let agents edit and measure the same part through MCP. ', '用图形界面或 Rust 建模。让智能体通过 MCP 修改和测量同一个零件。')}<span>{t('Review changes in Git.', '在 Git 中审阅变更。')}</span></p>
          <div class="hero-actions">
            <a class="btn solid" href="#model" onClick={()=>setMode('rust')}>{t('Explore the code','查看源码')} <Arrow down/></a>
            <button class="play" onClick={()=>play(0)}>{t('Watch film','观看短片')} <time datetime="PT24S">0:24</time></button>
          </div>
        </div>
      </section>
      <div class="rail"><span>01 <i>/</i> {t('Motor plate','电机安装板')}</span><span>Ø21.0 → Ø22.4 mm</span><span>Rust DSL <i>/</i> MCP <i>/</i> Apache 2.0</span></div>
      <Model sample={sample()} setSample={setSample} mode={mode()} setMode={setMode} open={k=>open(k)}/>
      <Fit/>
      <Local/>
      <section class="padded films" id="films">
        <h2>{t('Films','影片')}</h2>
        <For each={films}>{(item,index)=>
          <button onClick={()=>play(index())}>
            <img loading="lazy" src={'/'+item.poster+'.jpg'} alt="" width="1920" height="1080"/>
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
    <dialog class="film" aria-labelledby="film-title" ref={el=>{dialog=el}} onClose={()=>movie.pause()}>
      <header><span id="film-title">{films[film()].title()}</span><button aria-label={t('Close film','关闭影片')} onClick={()=>dialog.close()}>×</button></header>
      <video playsinline controls ref={el=>{movie=el}}>
        <track kind="subtitles" src={'/films/'+films[film()].file+'.zh.vtt'} srclang="zh" label="中文"/>
      </video>
    </dialog>
    <Workbench register={handler=>{open=handler}}/>
  </>
}
