import { SegmentedControl, SegmentedControlItem } from '@ui-sdk/solid/segmented-control'
import { t } from '../i18n'
import { diameter, gap, downloadPlate, source, volume } from '../plate'
import { Arrow } from '../ui'
import rustUrl from '../plate-224.rs?url'

export type Mode = 'rust' | 'diff' | 'agent'

export function Model(props: {
  sample: number
  setSample: (key: number) => void
  mode: Mode
  setMode: (m: Mode) => void
  open: (key: number) => void
}) {
  const key = () => props.sample
  const radius = () => 25 * key() / 73
  const copy = () => ({
    rust: [t('Define the part in Rust.', '用 Rust 定义零件。'),
      t('The bore diameter drives the cut radius. Move the slider to see the Rust source CADIO reads back from the model.', '切孔半径由孔径决定。拖动滑块，查看 CADIO 从模型回读的 Rust 源码。')],
    diff: [t('Review the edit in Git.', '在 Git 中审阅变更。'),
      t('Compare the Rust source with the original 21 mm design. The cut still uses half the diameter.', '对比原始孔径为 21 mm 的设计。切孔半径仍取直径的一半。')],
    agent: [t('Check the model from the CLI.', '用命令行复核模型。'),
      t('An agent can rebuild the exported document and check its volume. Download this sample to repeat the measurement locally.', '智能体可从导出的文档重建零件，检查内核返回的体积。下载当前样本，在本地复核结果。')],
  })[props.mode]
  const example = () => {
    if (props.mode === 'agent') {
      return '$ cadio run plate-' + diameter(key()) + '.cadio\n\n' +
        '# ' + t('Recorded kernel volume', '内核体积记录') + '\n' + volume(key()) +
        '\n\n# ' + t('Nominal radial clearance', '标称径向间隙') +
        '\n(' + diameter(key()) + ' − 22.0) / 2 = ' + gap(key())
    }
    const lines = source(key()).trimEnd().split('\n')
    const index = lines.findIndex(line => line.includes('let bore:'))
    if (props.mode === 'diff') {
      if (key() === 210) return t('No change from the original.', '与原始版本相同。')
      return ['diff --git a/plate.rs b/plate.rs', '@@ -'+(index+1)+',4 +'+(index+1)+',4 @@',
        '-' + source(210).split('\n')[index], '+' + lines[index], ...lines.slice(index+1,index+4).map(line=>' '+line)].join('\n')
    }
    return lines.filter(line => !line.startsWith('//')).join('\n').trim()
  }
  // Keep the copied source intact while grouping call arguments on narrow screens.
  const snippet = () => example().split('\n').map((line, n) => {
    const call = line.match(/^( +)(\.\w+\()("[^"]+", "[^"]+",) (.+)\)$/)
    const content = call
      ? <><span class="indent">{call[1]}</span>{call[2]}<span class="args">{call[3]} <span>{call[4]}</span></span><span class="end-call">)</span></>
      : line.split(/(\d+\.\d+)/g).map((text, i) =>
        i % 2 && (text === diameter(key()) || Number(text) > 1000) ? <mark>{text}</mark> : text)
    return <>{n ? '\n' : ''}{content}</>
  })
  return <section id="model" class="padded">
    <div class="intro" id="workbench">
      <h2>{t('One part.', '同一个零件，')}<br/>{t('Three ways in.', '三种操作方式。')}</h2>
      <p>{t('A 22 mm motor pilot won’t fit a 21 mm hole. Change the bore and follow the edit from geometry to source to agent.', '直径 22 mm 的电机定位凸台装不进 21 mm 的孔。试着改变孔径，看几何、源码和智能体指令怎样联动。')}</p>
    </div>
    <div class="demo">
      <div class="model-stage">
        <div class="bar"><span>plate.cadio</span><button onClick={() => props.open(key())}>{t('Open workbench','打开工作台')} <Arrow/></button></div>
        <div class="plate">
          <img src={'/plate/1-'+key()+'.webp'} alt={t('Motor plate, top view','安装板俯视图')} width="1050" height="1050"/>
          <svg viewBox="0 0 500 500" aria-hidden="true">
            <circle cx="245" cy="265" r={radius()}/><path d={'M'+(245-radius())+' 265H'+(245+radius())}/>
          </svg>
          <output for="bore">Ø{diameter(key())}</output>
        </div>
        <div class="control"><label for="bore">{t('Bore diameter','孔径')} <span>mm</span></label>
          <input id="bore" type="range" min="200" max="240" value={key()} aria-valuetext={diameter(key())+' mm'}
            onInput={e=>props.setSample(e.currentTarget.valueAsNumber)}/>
          <button onClick={()=>props.setSample(key()===210?224:210)}>{key()===210?t('Try 22.4','试试 22.4'):t('Original','恢复原值')}</button>
        </div>
      </div>
      <div class="panel">
        <SegmentedControl class="tabs" aria-label={t('Source view','源码视图')} value={props.mode} onValueChange={v=>v && props.setMode(v)}>
          <SegmentedControlItem value="rust">Rust DSL</SegmentedControlItem>
          <SegmentedControlItem value="diff">Git diff</SegmentedControlItem>
          <SegmentedControlItem value="agent">Agent · CLI</SegmentedControlItem>
        </SegmentedControl>
        <div class="inside"><h3>{copy()[0]}</h3><div id="description">{copy()[1]}</div>
          <pre tabindex="0" aria-label={copy()[0]}>{snippet()}</pre>
        </div>
        <div class="result"><section>{t('Plate volume','板材体积')}<b>{volume(key())}</b></section>
          <section>{t('Radial clearance','径向间隙')}<b>{gap(key())}</b></section></div>
      </div>
    </div>
    <div class="note"><span>{t('Local replay of 41 CADIO kernel measurements. Clearance uses nominal diameters.', '本地回放 41 组 CADIO 内核测量记录。间隙按标称直径计算。')}</span>
      {props.mode==='agent' ?
        <button onClick={()=>downloadPlate(key())}>{t('Download','下载')} plate-{diameter(key())}.cadio <Arrow down/></button> :
        <a href={rustUrl} download="plate-224.rs">{t('Download the 22.4 mm Rust source','下载 22.4 mm 版本的 Rust 源码')} <Arrow down/></a>}
    </div>
  </section>
}
