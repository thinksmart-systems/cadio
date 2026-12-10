import { createSignal } from 'solid-js'
import { QuickstartDialog } from './components/QuickstartDialog'
import { Architecture } from './sections/Architecture'
import { Header } from './sections/Header'
import { McpSection } from './sections/McpSection'
import { ParallaxOpening } from './sections/ParallaxOpening'
import { Personas } from './sections/Personas'
import { QuickstartFooter } from './sections/QuickstartFooter'
import { Roadmap } from './sections/Roadmap'
import { TrustComparison } from './sections/TrustComparison'
import { Workbench } from './sections/Workbench'

export function App() {
  const [headerVisible, setHeaderVisible] = createSignal(false)
  const [headerSolid, setHeaderSolid] = createSignal(false)
  let qsDialog: HTMLDialogElement | undefined

  const handleHeaderState = (visible: boolean, solid: boolean) => {
    if (visible !== headerVisible()) setHeaderVisible(visible)
    if (solid !== headerSolid()) setHeaderSolid(solid)
  }

  return (
    <>
      <Header
        visible={headerVisible()}
        solid={headerSolid()}
        onOpenQuickstart={() => qsDialog?.showModal()}
      />

      <ParallaxOpening onHeaderState={handleHeaderState} />

      <main class="engineering-main">
        <Workbench />
        <McpSection />
        <Personas />
        <TrustComparison />
        <Architecture />
        <Roadmap />
        <QuickstartFooter />
      </main>

      <QuickstartDialog
        ref={(el) => {
          qsDialog = el
        }}
        onClose={() => qsDialog?.close()}
      />
    </>
  )
}
