import { createEffect, createMemo, createSignal, For } from 'solid-js'
import { t } from '../i18n'
import { diameter, gap, volume } from '../plate'
import { project } from './Film'
import { Arrow } from '../ui'
import { fps, keys, anchors } from '../track.json'

const calls = ['cargo test --test fit pilot_22', 'bore = pilot + 2.0 * clearance', 'cadio run plate-22.cadio', 'cargo test --test fit']
const results = [gap(210), 'Ø21.0 → Ø22.4 mm', volume(224), 'Ø16 / Ø22 / Ø30 · +0.20 mm']
const titles = () => [
  t('Find the interference','定位干涉'), t('Write the rule in Rust','用 Rust 定义规则'),
  t('Rebuild the plate','重建安装板'), t('Verify three pilot sizes','复核三种凸台尺寸'),
]

export function Fit() {
  let video!: HTMLVideoElement, player!: HTMLElement
  const [time, setTime] = createSignal(0)
  const [playing, setPlaying] = createSignal(false)
  const [reduced, setReduced] = createSignal(false)
  const [failed, setFailed] = createSignal(false)
  const still = () => reduced() || failed()
  const step = createMemo(() => time()<4.65 ? 0 : time()<7.05 ? 1 : time()<9.5 ? 2 : 3)
  const sample = createMemo(() => keys.findLast(([frame])=>frame<=time()*fps)![1])
  const poster = () => time()===0 ? 0 : step()+1
  const label = () => still() ? (poster()===4?t('Restart','重头看'):t('Next','下一步'))
    : playing()?t('Pause','暂停'):time()>=11.98?t('Replay','重播'):t('Play','播放')
  const clock = () => still() ? '0'+poster()+' / 04' : '0:'+String(Math.floor(time())).padStart(2,'0')+' / 0:12'

  let pending = 0, raf = 0, objectUrl = ''
  let loading: Promise<void> | undefined
  const controller = new AbortController()

  // Static hosts may return 200 for a Range request. Buffer this small, fixed
  // clip on first interaction so every chapter is seekable even on those hosts.
  function load() {
    return loading ??= fetch('/fit/fit.mp4', { signal: controller.signal })
      .then(response => {
        if (!response.ok) throw new Error(response.statusText)
        return response.blob()
      })
      .then(blob => {
        if (controller.signal.aborted) return
        objectUrl = URL.createObjectURL(blob)
        video.src = objectUrl
      })
  }
  function stop() {
    cancelAnimationFrame(raf)
    video.pause()
    setPlaying(false)
  }
  function fallback() {
    stop()
    setFailed(true)
  }
  function tick() {
    setTime(video.currentTime)
    if (!video.paused) raf = requestAnimationFrame(tick)
  }
  function seek(t: number) {
    stop()
    setTime(t)
    pending = t
    if (still()) return
    if (video.readyState) video.currentTime = t
    else load().catch(fallback)
  }
  async function toggle() {
    if (still()) return seek(anchors[(poster()+1)%anchors.length])
    if (playing()) return stop()
    if (time()>=11.98) seek(0)
    setPlaying(true)
    try {
      await load()
      if (playing() && !controller.signal.aborted) await video.play()
    } catch (error) {
      if (!(error instanceof DOMException && error.name==='AbortError')) fallback()
    }
  }
  function select(index: number) {
    seek(anchors[index+1])
    const box = player.getBoundingClientRect()
    if (box.top<0 || box.bottom>innerHeight) player.scrollIntoView({block:'nearest',behavior:still()?'instant':'smooth'})
  }

  createEffect(() => undefined, () => {
    const media = matchMedia('(prefers-reduced-motion: reduce)')
    function adapt() {
      stop()
      setReduced(media.matches)
      if (media.matches) setTime(anchors[poster()])
      else if (time() || video.readyState) seek(time())
    }
    const hide = () => {if (document.hidden) stop()}
    const observer = new IntersectionObserver(entries=>{if (!entries.at(-1)?.isIntersecting) stop()})
    observer.observe(player)
    document.addEventListener('visibilitychange',hide)
    media.addEventListener('change',adapt)
    adapt()
    return () => {
      cancelAnimationFrame(raf)
      controller.abort()
      if (objectUrl) URL.revokeObjectURL(objectUrl)
      observer.disconnect()
      document.removeEventListener('visibilitychange',hide)
      media.removeEventListener('change',adapt)
    }
  })

  return <section id="fit" class="proof padded" aria-labelledby="fit-title">
    <div class="intro" id="mcp">
      <h2 id="fit-title">{t('Let the agent','让智能体')}<br/>{t('check its work.','复核修改结果。')}</h2>
      <p>{t('The agent replaces a fixed diameter with a rule in Rust. The CADIO CLI rebuilds the plate. The same test now checks three motor sizes.', '智能体把固定孔径改写成 Rust 公式，用 CADIO CLI 重建安装板，再用同一套测试验证三种电机尺寸。')}</p>
    </div>
    <div class="fit-grid">
      <figure class="fit-player" ref={el=>{player=el}}>
        <div class="fit-readings">
          <span>{t('Bore','孔径')}<b>Ø{diameter(sample())} mm</b></span>
          <span>{t('Radial clearance','径向间隙')}<b>{gap(sample())}</b></span>
        </div>
        <div class="fit-shot" onClick={toggle}>
          <video ref={el=>{video=el}} muted playsinline preload="none" poster="/fit/0.jpg" hidden={still()}
            aria-label={t('The 21 mm bore catches on the 22 mm pilot. The 22.4 mm bore clears it.','孔径 21 mm 时安装板受阻，扩大到 22.4 mm 后可以装入。')}
            onLoadedMetadata={()=>{video.currentTime=pending}}
            onPlay={()=>{setPlaying(true);cancelAnimationFrame(raf);tick()}}
            onPause={()=>setPlaying(false)} onEnded={()=>{stop();setTime(12)}} onError={fallback}/>
          <img hidden={!still()} src={still()?'/fit/'+poster()+'.jpg':undefined} alt={titles()[step()]}/>
        </div>
        <figcaption>
          <button class="btn solid" onClick={toggle}><svg viewBox="0 0 16 16" aria-hidden="true">
            <path d={playing()?'M2 1H6V15H2ZM10 1H14V15H10Z':'M3 1L15 8L3 15Z'}/>
          </svg>{label()}</button>
          <input type="range" min="0" max="12" value={time()} step="0.05" hidden={still()} onInput={e=>seek(e.currentTarget.valueAsNumber)}
            aria-label={t('Replay position','回放进度')} aria-valuetext={clock()+' · '+titles()[step()]}/>
          <time>{clock()}</time>
        </figcaption>
      </figure>
      <div class="fit-steps" aria-label={t('Jump to a recorded step','查看指定步骤')} role="group">
        <For each={calls}>{(call,j)=>
          <button aria-pressed={step()===j()?'true':'false'} onClick={()=>select(j())}>
            <span>0{j()+1}</span><strong>{titles()[j()]}</strong><code>{call}</code><b>{results[j()]}</b>
          </button>
        }</For>
      </div>
    </div>
    <div class="note"><span>{t('Recorded test results. The animation shows the Ø22 mm pilot. Clearance uses nominal diameters.', '回放实际测试结果。动画展示 Ø22 mm 凸台，径向间隙按标称直径计算。')}</span>
      <a href={project}>{t('Run the film project','复现影片工程')} <Arrow/></a>
    </div>
  </section>
}
