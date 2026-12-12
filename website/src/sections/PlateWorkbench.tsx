import { createSignal } from 'solid-js'
import { SegmentedControl, SegmentedControlItem } from '@ui-sdk/solid/segmented-control'
import { t } from '../i18n'
import { diameter, downloadPlate, gap, parameter, volume } from '../plate'
import { Wordmark } from '../ui'
import '../styles/workbench.css'

export function Workbench(props: { register: (open: (key: number) => void) => void }) {
  const [key, setKey] = createSignal(210)
  const [view, setView] = createSignal('0')
  let bench!: HTMLDialogElement, review!: HTMLDialogElement, editor!: HTMLFormElement
  let input!: HTMLInputElement, tag!: HTMLButtonElement
  const label = () => diameter(key())
  const leader = () => [[354,311,185], [490 + key()/2,530 - .468*key(),256], [439,267,145]][Number(view())]
  const update = (k: number) => {
    editor.hidden = true
    setKey(k)
  }
  function edit() {
    editor.hidden = false
    input.value = label()
    input.focus()
    input.select()
  }
  props.register(k => {
    update(k)
    setView('0')
    bench.showModal()
  })
  return <dialog class="bench" aria-label={t('Motor plate workbench','安装板工作台')} ref={el=>{bench=el}}
    onCancel={e=>{if(!editor.hidden){e.preventDefault();editor.hidden=true;tag.focus()}}}>
    <header>
      <button class="logo" onClick={()=>bench.close()} aria-label={t('Close workbench','关闭工作台')}><Wordmark/></button>
      <button onClick={()=>{setView('0');update(210)}}>{t('Reset','重置')}</button>
      <button onClick={()=>review.showModal()}>{t('Review','审阅')}</button>
      <strong>plate.cadio</strong>
      <button class="btn solid" onClick={()=>downloadPlate(key())}>{t('Export','导出')} ↓</button>
    </header>
    <main>
      <aside class="tree">
        <h2>{t('Model','模型')}</h2>
        <button onClick={()=>setView('0')}><svg viewBox="0 0 24 24"><path d="m3 7 9-5 9 5-9 5zM3 7v10l9 5 9-5V7M12 12v10"/></svg>{t('Assembly','装配')}</button>
        <button onClick={()=>setView('1')}><svg viewBox="0 0 24 24"><path d="M2 10l10-6 10 6-10 6zM2 10v4l10 6 10-6v-4M12 16v4"/></svg>{t('Plate blank','板坯')}</button>
        <button class="child" onClick={edit}><svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="8"/><path d="M3 21 21 3"/></svg>{t('Bore','中心孔')}</button>
        <button onClick={()=>setView('2')}><svg viewBox="0 0 24 24"><path d="m3 7 9-5 9 5-9 5zM3 7v10l9 5 9-5V7M12 12v10"/></svg>{t('Motor','电机')} <span class="mono">REF</span></button>
      </aside>
      <section class="stage">
        <SegmentedControl class="views" aria-label={t('Camera','视图')} value={view()} onValueChange={v=>v && setView(v)}>
          <SegmentedControlItem value="0">{t('Exploded','分解')}</SegmentedControlItem>
          <SegmentedControlItem value="1">{t('Top','俯视')}</SegmentedControlItem>
          <SegmentedControlItem value="2">{t('Fit','配合')}</SegmentedControlItem>
        </SegmentedControl>
        <div class="object">
          <img id="part" loading="lazy" src={'/plate/'+view()+'-'+key()+'.webp'} alt={t('Plate and reference motor','安装板与参考电机')}/>
          <svg id="leader" viewBox="0 0 1000 1000" stroke="currentColor" stroke-width="2">
            <path fill="none" d={'M'+leader()[0]+' '+leader()[1]+'L600 '+leader()[2]+'H675'}/>
            <circle r="8" cx={leader()[0]} cy={leader()[1]} fill="var(--signal)"/>
          </svg>
          <button id="tag" ref={el=>{tag=el}} style={{top:leader()[2]/10+'%'}} onClick={edit} aria-label={t('Edit bore diameter','编辑孔径')}>
            Ø{label()} <svg width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5"><path d="M2 14l3-.5 9-9-2.5-2.5-9 9zM10 3.5l2.5 2.5"/></svg>
          </button>
          <form id="editor" ref={el=>{editor=el}} hidden onSubmit={e=>{e.preventDefault();update(Math.round(input.valueAsNumber*10));tag.focus()}}>
            <div class="row"><label for="num">{t('Bore','孔径')} · mm</label>
              <button type="button" onClick={()=>{editor.hidden=true;tag.focus()}} aria-label={t('Cancel','取消')}>✕</button></div>
            <div class="row"><input type="number" id="num" min="20" max="24" step="0.1" required ref={el=>{input=el}}/>
              <button class="btn solid">{t('Apply','应用')}</button></div>
          </form>
        </div>
      </section>
      <aside class="right">
        <h2>{t('Parameters','参数')}</h2>
        <section class="datum"><div class="row"><h3><label for="slider">{t('Bore diameter','孔径')}</label></h3>
          <button onClick={()=>update(key()===224?210:224)}>{key()===224?t('Original','恢复原值'):t('Try 22.4','试试 22.4')}</button></div>
          <output id="size" for="slider">{label()}</output><small>mm</small>
          <input type="range" min="200" max="240" value={key()} id="slider" aria-valuetext={label()+' mm'} onInput={e=>update(e.currentTarget.valueAsNumber)}/>
          <div class="row mini"><span>20.0</span><span>24.0</span></div>
        </section>
        <section class="datum"><h3>{t('Nominal fit','标称配合')}</h3>
          <div class="row"><span>{t('Pilot','定位凸台')}</span><span class="mono">Ø22.00 mm</span></div>
          <div class="row"><span>{t('Radial clearance','径向间隙')}</span><span class="mono">{gap(key())}</span></div>
          <div id="result" aria-live="polite">{key()<220?t('Bore too small','孔径过小'):key()===220?t('Line to line','零间隙'):t('Pilot clears the bore','凸台可通过')}</div>
          <p id="hint">{key()<220?t('Increase the bore to clear the pilot.','增大孔径以避开定位凸台。'):t('Check tolerances before machining.','加工前请核对公差。')}</p>
        </section>
        <section class="datum"><h3>{t('Plate volume','板材体积')}</h3><div id="volume">{volume(key())}</div></section>
        <button class="btn outline" onClick={()=>review.showModal()}>{t('Review change','审阅变更')} ↗</button>
      </aside>
    </main>
    <footer><button onClick={()=>bench.close()}>← {t('Back to CADIO','返回官网')}</button><span>{t('Plate blank · reference motor','板坯 · 参考电机')}</span><span>{t('Nominal geometry only','仅展示标称几何')} · mm</span></footer>
    <dialog id="review" ref={el=>{review=el}} aria-labelledby="review-title">
      <div class="row"><h2 id="review-title">{t('Review change','审阅变更')}</h2><button aria-label={t('Close','关闭')} onClick={()=>review.close()}>×</button></div>
      <h3>{t('Document · parameter','文档 · 参数')}</h3>
      <pre>{(key()===210?'  ! param bore = 21':'− ! param bore = 21\n+ ! param bore = '+label())+'\n  ! bind h2.radius = bore / 2'}</pre>
      <h3>Agent · MCP</h3><pre>{parameter(key())+'\nobserve.report {}'}</pre>
      <p class="quiet">{t('Export saves the plate only. Clearance uses the nominal pilot diameter.','仅导出安装板。间隙根据定位凸台的标称直径计算。')}</p>
    </dialog>
  </dialog>
}
