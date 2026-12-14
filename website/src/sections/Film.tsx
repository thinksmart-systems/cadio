import { createSignal } from 'solid-js'
import { locale, REPO_URL, t, toggleLocale } from '../i18n'
import { Arrow, Wordmark } from '../ui'
import '../styles/film.css'

export const films = [
  {file:'The-Last-Stroke', poster:'/films/The-Last-Stroke.jpg', length:25, title:()=>t('The Last Stroke','最后一笔')},
  {file:'Plate', poster:'/Demo.jpg', length:36, title:()=>t('Review a change','审阅一次变更')},
]
export const project = REPO_URL + '/tree/main/website/film'

export function Film(props: {
  page?: boolean
  register: (start: (index: number) => void) => void
}) {
  const [index, setIndex] = createSignal(0)
  const [state, setState] = createSignal<'cover'|'watch'|'end'|'error'>('cover')
  const current = () => films[index()]
  let movie!: HTMLVideoElement
  let modal!: HTMLDialogElement

  function start(i: number) {
    if (!props.page && !modal.open) modal.showModal()
    setIndex(i)
    setState('watch')
    const path = '/films/' + films[i].file
    movie.replaceChildren()
    for (const lang of i === 0 ? ['zh','en'] : ['zh']) {
      const track = document.createElement('track')
      track.kind = 'subtitles'
      track.srclang = lang
      track.label = lang === 'zh' ? '中文' : 'English'
      track.src = path + '.' + lang + '.vtt'
      track.default = lang === 'zh' && locale() === 'zh'
      movie.append(track)
    }
    movie.src = path + '.mp4'
    movie.play().catch(() => { /* A denied play request leaves native controls available. */ })
    requestAnimationFrame(() => movie.focus({preventScroll:true}))
  }
  props.register(start)

  function reset() {
    movie.pause()
    movie.removeAttribute('src')
    movie.replaceChildren()
    movie.load()
    setState('cover')
  }
  const content = () => <>
    <header>
      {props.page ? <a class="logo" href="/"><Wordmark/></a> :
        <a href={index() === 0 ? '/film' : '/#films'}>{current().title()} <Arrow/></a>}
      {props.page ? <button onClick={toggleLocale}>{t('中文','EN')}</button> :
        <button class="dismiss" aria-label={t('Close film','关闭影片')} onClick={()=>modal.close()}>×</button>}
    </header>
    <div class="screen">
      {props.page && <button class="cover" hidden={state()!=='cover'} onClick={()=>start(0)}>
        <img src={films[0].poster} width="1920" height="1080" alt=""/>
        <span class="btn solid play">{t('Watch the film','观看影片')} <time>0:25</time></span>
      </button>}
      <video ref={el=>{movie=el}} aria-label={current().title()} controls playsinline preload="none"
        hidden={state()!=='watch' && !(state()==='end' && index()===1)}
        onPlay={()=>setState('watch')} onEnded={()=>setState('end')}
        onError={()=>{if(movie.hasAttribute('src'))setState('error')}}/>
      {index()===0 && state()==='end' && <div class="endcard">
        <img src="/films/signature.jpg" width="1920" height="1080" alt="CADIO for people and agents."/>
      </div>}
      {state()==='error' && <p role="alert">{t('Playback failed.','播放失败。')} <a href={'/films/'+current().file+'.mp4'} download>{t('Download MP4','下载 MP4')} ↓</a></p>}
    </div>
    <div class="credits">
      {props.page && <h1>{current().title()}</h1>}
      <div class="next" hidden={state()==='watch'||state()==='cover'}>
        <a class="btn" href="/#download" onClick={()=>modal?.close()}>{t('Download beta','下载 Beta')} <Arrow down/></a>
        <a href="/#try" onClick={()=>modal?.close()}>{t('Try the same model','试用同款模型')} <Arrow/></a>
        {index()===0 ? <a href={project}>{t('View source','查看源码')} <Arrow/></a> :
          <a href="/plate/Replay.zip" download>{t('Replay files','复现文件')} <Arrow down/></a>}
        <button onClick={()=>start(index())}>{t('Replay','重播')}</button>
      </div>
      {props.page && state()==='cover' && <span class="mono">01　 /　 {t('Brand film','品牌影片')}　 00:25</span>}
    </div>
  </>
  return props.page ? <main class="cinema">{content()}</main> :
    <dialog class="cinema" aria-label={t('Film player','影片播放器')} onClose={reset} ref={el=>{modal=el}}>{content()}</dialog>
}
