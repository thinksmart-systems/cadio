import { createSignal } from 'solid-js'

export type Locale = 'en' | 'zh'

export const LANG_COOKIE = 'cadio_lang'
export const SITE_URL = 'https://usecad.io'
export const REPO_URL = 'https://github.com/thinksmart-systems/cadio'
export const ALAN_URL = 'https://alanworks.app'
export const M3_URL = 'https://m3.thinksmart.systems'
export const SLOWPAGE_URL = 'https://slowpage.app'

export const MCP_SNIPPETS = {
  claude: `claude mcp add cadio -- cadio mcp --headless --allow "$PWD"`,
  cursor: `{
  "mcpServers": {
    "cadio": {
      "command": "cadio",
      "args": ["mcp", "--headless", "--allow", "\${workspaceFolder}"]
    }
  }
}`,
  codex: `codex mcp add cadio -- cadio mcp --headless --allow "$PWD"`,
  antigravity: `{
  "mcpServers": {
    "cadio": {
      "command": "cadio",
      "args": ["mcp", "--headless", "--allow", "/path/to/workspace"]
    }
  }
}`,
} as const

export type McpClient = keyof typeof MCP_SNIPPETS

export const QUICKSTART_CMD = `git clone ${REPO_URL}.git
cd cadio
cargo fetch --locked
just ui          # desktop workbench
just agent-demo  # 264-command agent check`

export function detectInitialLocale(): Locale {
  if (typeof document === 'undefined') return 'en'
  const match = document.cookie.match(/(?:^|;\s*)cadio_lang=(en|zh)(?:;|$)/)
  if (match) return match[1] as Locale
  return document.documentElement.lang.startsWith('zh') ? 'zh' : 'en'
}

const [locale, setLocaleSignal] = createSignal<Locale>(detectInitialLocale())

export { locale }

export function setServerLocale(next: Locale) {
  setLocaleSignal(next)
}

export function setLocale(next: Locale) {
  if (typeof document !== 'undefined') {
    document.cookie = `${LANG_COOKIE}=${next}; Path=/; Max-Age=31536000; SameSite=Lax`
    document.documentElement.lang = next === 'zh' ? 'zh-CN' : 'en'
    document.title = CONTENT[next].metaTitle
  }
  setLocaleSignal(next)
}

export function toggleLocale() {
  setLocale(locale() === 'en' ? 'zh' : 'en')
}

export const CONTENT = {
  en: {
    metaTitle: 'CADIO — Engineering, Computed.',
    nav: {
      dsl: 'Live model',
      mcp: 'Agents',
      architecture: 'Architecture',
      roadmap: 'Roadmap',
      quickstart: 'Get started',
      langToggle: '中文',
    },
    scenes: {
      scroll: 'Scroll',
      railLabel: 'Story chapters',
      rail: {
        s1: 'Overview',
        s2: 'One model',
        s3: 'Shop floor',
        workbench: 'Live model',
      },
      s1: {
        headline: 'Engineering, computed.',
        body: 'A pure-Rust B-Rep kernel, a live Rust DSL and 264 typed commands — for engineers and their agents.',
      },
      s2: {
        kicker: 'Unified Engineering Model',
        headline: 'One model. No binary black boxes.',
        body: 'Geometry, assembly occurrences, the bill of materials and 2D drawings share one persistent topological identity. Change a part once and every downstream view follows.',
      },
      s3: {
        kicker: 'Drawings & exchange',
        headline: 'Checked geometry, ready for the shop floor.',
        body: 'Associative hidden-line drawings, plus pure-Rust STEP AP214/AP242, 3MF, STL, DXF, SVG and vector PDF export. No vendor runtime anywhere in the chain.',
        cta: 'Try the live model',
      },
    },
    workbench: {
      eyebrow: 'Live model',
      heading: 'Change one number. Everything downstream follows.',
      lead: 'Drag the wall thickness. The Rust source, the Git diff, the section view and the mass all recompute from one model — and the MinWall rule refuses a wall that is too thin.',
      wallLabel: 'Wall thickness',
      wallHint: 'Try going below 1.5 mm.',
      modes: {
        dsl: 'Rust DSL',
        diff: 'Git diff',
        program: 'Document program',
      },
      section: 'Section A–A · HLR',
      metrics: {
        volume: 'Material volume',
        mass: '6061-T6 mass',
        minWall: 'MinWall ≥ 1.5 mm',
        statusPass: 'Pass',
        statusFail: 'Refused · wall too thin',
      },
    },
    mcp: {
      eyebrow: 'For agents',
      heading: 'Agents get geometry facts, not screenshots.',
      lead: 'Connect Claude Code, Cursor, Codex or Antigravity over stdio MCP. Every call returns typed geometry facts or a structured refusal — never a silent approximation.',
      configTitle: 'Add Cadio to your agent',
      responseLabel: 'Kernel response',
      notePrefix: 'The same 264 typed commands run over the desktop UI, the headless CLI (',
      noteMid1: '), the Unix socket (',
      noteMid2: ') and MCP (',
      noteSuffix: ').',
      steps: [
        {
          id: 'clash',
          label: 'Inspect clash',
          cmd: 'observe.clash { target: "housing_base", tool: "top_lid" }',
          status: 'Clash: 3,526.6 mm³ of interference',
          tone: 'fail' as const,
          summary:
            'The kernel measures the exact overlap between the lid flange and the internal boss. The agent reads a number, not a rendering.',
        },
        {
          id: 'patch',
          label: 'Propose patch',
          cmd: 'doc.set_parameter { name: "wall_mm", value: 2.4 }\ndoc.place { id: "top_lid", z: 32.0 }',
          status: 'Patch staged against base sha256:9f4a…c21e',
          tone: 'neutral' as const,
          summary:
            'Agent edits come back as a reviewable patch bound to the base revision, so they can never silently overwrite a human working on the same file.',
        },
        {
          id: 'verify',
          label: 'Verify',
          cmd: 'observe.clash { target: "housing_base", tool: "top_lid" }\nobserve.report',
          status: '0 clashes · closed manifold · ready for STEP',
          tone: 'pass' as const,
          summary:
            'Closed shells, manifold edges, mass and minimum-wall rules all pass before a fabrication file leaves the workspace.',
        },
      ],
      rig: {
        fig: 'Fig. 1',
        title: 'Clash metrology rig',
        hint: 'Pick a step to move the lid and the dial',
      },
    },
    channels: {
      eyebrow: 'Four channels',
      heading: 'The same 264 commands, wherever you work.',
      lead: 'Desktop UI, CLI, Unix socket and MCP all run one closed command registry. Pick a cartridge in the figure: the stroke, the stamp and the document digest come out identical.',
      figure: {
        fig: 'Fig. 2',
        title: 'Channel press',
        aria: 'A press with four channel cartridges on one carriage, stamping the same workpiece',
        hint: 'One ram · one model',
        indexing: 'indexing…',
        pickerLabel: 'Channel',
        names: ['Desktop UI', 'CLI', 'Socket', 'MCP'],
      },
      items: [
        {
          channel: 'Desktop UI',
          role: 'Mechanical & hardware engineers',
          desc: 'Model in the native GPUI + wgpu workbench with live Rust DSL sync, associative mates and exact HLR drawings.',
          cmd: 'just ui',
        },
        {
          channel: 'MCP',
          role: 'Coding agents',
          desc: 'Give Claude Code, Cursor, Codex or Antigravity 264 typed B-Rep tools, with structured refusals and patch review.',
          cmd: 'cadio mcp --headless --allow "$PWD"',
        },
        {
          channel: 'CLI',
          role: 'CI & geometry pipelines',
          desc: 'Rebuild deterministically, gate on MinWall, Mass and Fit, and export STEP, 3MF or PDF headlessly.',
          cmd: 'cadio run examples/benchmarks/nema17_bracket.cadio',
        },
      ],
    },
    trust: {
      eyebrow: 'Local-first',
      heading: 'Your geometry never leaves your machine.',
      lead: 'No cloud-streamed kernel, no closed plugin host. Cadio runs entirely on your workstation, with no vendor runtime underneath.',
      pillars: [
        {
          title: 'No cloud geometry',
          body: 'STEP assemblies, drawings and tolerances stay on your workstation. After one crate fetch, everything runs offline.',
        },
        {
          title: 'Safe Rust, Apache-2.0',
          body: '~251k lines with unsafe_code denied in all six crates and 1,887 tests. No C++ kernel, no OCCT.',
        },
        {
          title: 'Plain Git, not a PDM',
          body: 'The Rust DSL and the plain-text # cadio-document 2 format diff, branch and review in the Git workflow you already use.',
        },
        {
          title: 'Refusals are data',
          body: 'Outside its documented analytic closure the kernel returns KernelError::Unsupported instead of quietly approximating.',
        },
      ],
      compareCaption: 'Architecture comparison',
      columns: ['', 'CADIO', 'Cloud-streamed CAD', 'Legacy CAD + AI plugin'],
      rows: [
        ['Geometry runs', 'Locally, pure-Rust B-Rep', 'On a remote GPU, streamed', 'In a closed C++ desktop'],
        ['Source of truth', 'Rust DSL + text Document Program', 'Proprietary cloud script', 'Opaque binary files'],
        ['Agent surface', '264 typed commands (UI · CLI · MCP)', 'Cloud API or built-in chat', 'Host macros and UI hooks'],
        ['License', 'Apache-2.0, no telemetry', 'SaaS subscription', 'Seat license + vendor PDM'],
      ],
    },
    architecture: {
      eyebrow: 'Architecture',
      heading: 'Six crates. No vendor kernel underneath.',
      lead: '~251k lines of safe Rust and 1,887 tests. Dependencies point one way — down, toward the shared Engineering Model.',
      locLabel: 'lines',
      note: 'Each layer depends only on layers below it. Exchange and Viewer never depend on each other, and no core crate depends on a UI toolkit.',
      crates: [
        { tier: 'Shell', name: 'cadio-app', loc: 96.8, role: 'GPUI + wgpu desktop, the 264-command registry, headless CLI, Unix socket and MCP bridge.' },
        { tier: 'Front end', name: 'cadio-design', loc: 25.6, role: 'Typed Rust DSL, Document Program lifting and lowering, units and rule checks.' },
        { tier: 'Exchange', name: 'cadio-exchange', loc: 19.5, role: 'STEP AP214/AP242, STL, 3MF, DXF R12, SVG, glTF 2.0 and vector PDF codecs.' },
        { tier: 'Viewer', name: 'cadio-viewer', loc: 2.6, role: 'Host-neutral display prep, camera, picking, section, explode and drawing sheets.' },
        { tier: 'Kernel', name: 'cadio-kernel', loc: 94.6, role: 'B-Rep evaluation, booleans, blends, sweeps, lofts, shell, healing, HLR, mass and wall queries.' },
        { tier: 'Model', name: 'cadio-model', loc: 12.6, role: 'Topology, analytic and NURBS geometry, tolerances and the Document Program. No workspace deps.' },
      ],
    },
    roadmap: {
      eyebrow: 'Roadmap',
      heading: 'What works today, and what comes next.',
      lead: 'Every claim is backed by tests on main. Where the kernel stops, it says so with a structured refusal.',
      stages: [
        {
          id: 'stage1',
          tab: 'Today',
          title: 'Verified baseline',
          subtitle: 'Beyond open-source CAD',
          status: 'Verified on main',
          tone: 'pass' as const,
          items: [
            'Pure-Rust STEP AP214/AP242 round-trip with NURBS, PCURVEs, colours, assemblies and Check-to-Clean healing.',
            'Curved booleans (general_fuse), edge-chain and variable fillets, curved shell, 3D RMF sweeps, lofts and direct face modeling.',
            'Constrained 2D sketcher (lines, arcs, splines, patterns, DOF cues) and associative cross-file sub-assemblies with a computed BOM.',
            'Production HLR drawing sheets — ortho, section, detail and auxiliary views — exported to DXF, SVG and vector PDF.',
            '264 typed commands verified across the GPUI desktop, headless CLI, Unix socket and MCP.',
          ],
          boundary:
            'Boundary today: free-form B-Rep booleans and arbitrary face-to-face blends outside the documented analytic closure return structured refusals.',
        },
        {
          id: 'stage2',
          tab: 'Next',
          title: 'Modern CAD fluidity',
          subtitle: 'Toward Shapr3D and Onshape',
          status: 'In progress',
          tone: 'neutral' as const,
          items: [
            'Synchronous push-pull direct modeling that regenerates nearby blends automatically.',
            'PBR materials, IBL studio lighting, SSAO and crisp silhouette anti-aliasing.',
            'Compiled Rust feature plugins: typed parametric gears, threads, extrusions and snap-fits.',
            'Multi-SKU configuration tables and Git-native three-way semantic merge, with no cloud lock-in.',
            'Optional WASM + WebGPU review in the browser, with native desktop performance kept first.',
          ],
          boundary: 'Goal: single-binary speed and Git collaboration with frictionless everyday modeling.',
        },
        {
          id: 'stage3',
          tab: 'Horizon',
          title: 'Industrial depth',
          subtitle: 'Toward SolidWorks, CATIA and NX',
          status: 'Planned',
          tone: 'muted' as const,
          items: [
            'Long-tail dirty-STEP healing, validated against thousands of real industrial fixtures.',
            'Class-A G2/G3 surfacing, variational fairing and zebra reflection diagnostics.',
            'Sheet metal, molds and castings, weldments, and full ISO/ASME/GB GD&T and PMI.',
            'Out-of-core streaming and LOD instancing for 10k–100k+ part assemblies, plus open FEA/CAM interfaces.',
          ],
          boundary: 'Built strictly on the independent pure-Rust B-Rep foundation.',
        },
      ],
    },
    quickstart: {
      eyebrow: 'Get started',
      heading: 'Running locally in a few minutes.',
      lead: 'Apache-2.0. Fetch crates once against the committed lockfile; after that the desktop shell, the CLI and the full test suite run offline.',
      copy: 'Copy',
      copied: 'Copied',
      close: 'Close',
      viewGithub: 'Open on GitHub',
      readDocs: 'Read the architecture',
    },
    footer: {
      license: 'Apache-2.0 · An independent pure-Rust CAD stack by ThinkSmart Systems.',
      family: 'Also from ThinkSmart',
      links: {
        repo: 'Repository',
        docs: 'Architecture',
        mcp: 'MCP quickstart',
        roadmap: 'Roadmap',
      },
    },
  },
  zh: {
    metaTitle: 'CADIO — 可计算的工程几何',
    nav: {
      dsl: '实时模型',
      mcp: 'Agent 接入',
      architecture: '系统架构',
      roadmap: '演进路线',
      quickstart: '快速开始',
      langToggle: 'EN',
    },
    scenes: {
      scroll: '向下滚动',
      railLabel: '章节导航',
      rail: {
        s1: '概览',
        s2: '单一模型',
        s3: '直达车间',
        workbench: '实时模型',
      },
      s1: {
        headline: '可计算的工程几何。',
        body: '纯 Rust B-Rep 内核、实时 Rust DSL、264 条强类型命令——同时服务工程师与他们的 Agent。',
      },
      s2: {
        kicker: '统一工程模型',
        headline: '一个模型，没有二进制黑盒。',
        body: '3D 几何、装配实例、BOM 与 2D 工程图共享同一套持久拓扑身份。改一次零件，所有下游视图随之更新。',
      },
      s3: {
        kicker: '工程图与数据交换',
        headline: '校验过的几何，直接交给车间。',
        body: '关联式消隐（HLR）工程图，以及纯 Rust 实现的 STEP AP214/AP242、3MF、STL、DXF、SVG 与矢量 PDF 导出。整条链路不依赖任何商业运行库。',
        cta: '体验实时模型',
      },
    },
    workbench: {
      eyebrow: '实时模型',
      heading: '改一个数字，下游全部跟着变。',
      lead: '拖动壁厚滑块。Rust 源码、Git Diff、截面视图与质量都从同一个模型重新计算；壁太薄时，MinWall 规则会直接拒绝。',
      wallLabel: '壁厚',
      wallHint: '试试拖到 1.5 mm 以下。',
      modes: {
        dsl: 'Rust DSL',
        diff: 'Git Diff',
        program: '文档程序',
      },
      section: '截面 A–A · HLR',
      metrics: {
        volume: '材料体积',
        mass: '6061-T6 质量',
        minWall: 'MinWall ≥ 1.5 mm',
        statusPass: '通过',
        statusFail: '已拒绝 · 壁厚不足',
      },
    },
    mcp: {
      eyebrow: '面向 Agent',
      heading: 'Agent 拿到的是几何事实，不是截图。',
      lead: '通过 stdio MCP 接入 Claude Code、Cursor、Codex 或 Antigravity。每次调用都返回强类型的几何事实或结构化的拒绝原因，从不静默近似。',
      configTitle: '把 Cadio 接入你的 Agent',
      responseLabel: '内核返回',
      notePrefix: '同样的 264 条强类型命令，在桌面 UI、无头 CLI（',
      noteMid1: '）、Unix Socket（',
      noteMid2: '）与 MCP（',
      noteSuffix: '）上完全一致。',
      steps: [
        {
          id: 'clash',
          label: '干涉检测',
          cmd: 'observe.clash { target: "housing_base", tool: "top_lid" }',
          status: '检测到干涉：重叠体积 3,526.6 mm³',
          tone: 'fail' as const,
          summary: '内核精确计算上盖法兰与内部凸台的重叠体积。Agent 读到的是数字，而不是一张渲染图。',
        },
        {
          id: 'patch',
          label: '提交补丁',
          cmd: 'doc.set_parameter { name: "wall_mm", value: 2.4 }\ndoc.place { id: "top_lid", z: 32.0 }',
          status: '补丁已绑定基线 sha256:9f4a…c21e',
          tone: 'neutral' as const,
          summary: 'Agent 的修改以绑定基线版本的补丁形式返回，可审阅，也不会在人机协同时静默覆盖他人的编辑。',
        },
        {
          id: 'verify',
          label: '复检',
          cmd: 'observe.clash { target: "housing_base", tool: "top_lid" }\nobserve.report',
          status: '0 干涉 · 闭合流形 · 可导出 STEP',
          tone: 'pass' as const,
          summary: '闭壳、流形边、质量与最小壁厚规则全部通过，制造文件才会离开工作区。',
        },
      ],
      rig: {
        fig: 'Fig. 1',
        title: '干涉计量台',
        hint: '切换步骤，驱动上盖与百分表',
      },
    },
    channels: {
      eyebrow: '四个通道',
      heading: '同样的 264 条命令，在哪儿用都一样。',
      lead: '桌面 UI、CLI、Unix Socket 与 MCP 共用同一个封闭命令注册表。在图中任选一个通道卡座：冲程、压印与文档摘要都完全相同。',
      figure: {
        fig: 'Fig. 2',
        title: '通道冲压台',
        aria: '一台四工位冲压台：四个通道卡座装在同一滑台上，冲压同一个工件',
        hint: '一根冲杆 · 一个模型',
        indexing: '换位中…',
        pickerLabel: '通道',
        names: ['桌面 UI', 'CLI', 'Socket', 'MCP'],
      },
      items: [
        {
          channel: '桌面 UI',
          role: '机械与硬件工程师',
          desc: '在原生 GPUI + wgpu 工作台中交互建模，Rust DSL、装配配合与精确 HLR 工程图实时联动。',
          cmd: 'just ui',
        },
        {
          channel: 'MCP',
          role: '编程 Agent',
          desc: '为 Claude Code、Cursor、Codex 或 Antigravity 接入 264 条强类型 B-Rep 工具，带结构化拒绝与补丁审阅。',
          cmd: 'cadio mcp --headless --allow "$PWD"',
        },
        {
          channel: 'CLI',
          role: 'CI 与几何流水线',
          desc: '确定性重建模型，以 MinWall、质量、配合规则作为门禁，无头导出 STEP、3MF 或 PDF。',
          cmd: 'cadio run examples/benchmarks/nema17_bracket.cadio',
        },
      ],
    },
    trust: {
      eyebrow: '本地优先',
      heading: '你的几何数据，从不离开你的电脑。',
      lead: '没有云端串流内核，也没有闭源插件宿主。Cadio 完全运行在你的工作站上，底层不依赖任何商业运行库。',
      pillars: [
        {
          title: '零云端几何',
          body: 'STEP 装配体、工程图与公差数据始终留在本地。拉取一次依赖后即可完全离线运行。',
        },
        {
          title: '安全 Rust，Apache-2.0',
          body: '约 25.1 万行代码，六个 Crate 全部启用 unsafe_code = deny，1,887 个测试。没有 C++ 内核，没有 OCCT。',
        },
        {
          title: '用 Git，而不是 PDM',
          body: 'Rust DSL 与纯文本 # cadio-document 2 格式，直接在你现有的 Git 流程里 Diff、分支与评审。',
        },
        {
          title: '拒绝也是数据',
          body: '超出已声明解析闭包的操作返回 KernelError::Unsupported，而不是悄悄给出近似结果。',
        },
      ],
      compareCaption: '架构对比',
      columns: ['', 'CADIO', '云端串流 CAD', '传统 CAD + AI 插件'],
      rows: [
        ['几何在哪运行', '本地，纯 Rust B-Rep', '远端 GPU，画面串流', '闭源 C++ 桌面端'],
        ['真相源', 'Rust DSL + 纯文本文档程序', '专有云端脚本', '不可读的二进制文件'],
        ['Agent 接口', '264 条强类型命令（UI · CLI · MCP）', '云 API 或内置对话', '宿主宏与 UI 钩子'],
        ['授权', 'Apache-2.0，零遥测', 'SaaS 订阅', '席位授权 + 专有 PDM'],
      ],
    },
    architecture: {
      eyebrow: '系统架构',
      heading: '六个 Crate，底下没有商业内核。',
      lead: '约 25.1 万行安全 Rust 与 1,887 个测试。依赖只朝一个方向：向下，指向共享的工程模型。',
      locLabel: '行',
      note: '每一层只依赖它下面的层。Exchange 与 Viewer 互不依赖，任何核心 Crate 都不依赖 UI 工具包。',
      crates: [
        { tier: '外壳', name: 'cadio-app', loc: 96.8, role: 'GPUI + wgpu 桌面端、264 条命令注册表、无头 CLI、Unix Socket 与 MCP 桥。' },
        { tier: '前端', name: 'cadio-design', loc: 25.6, role: '强类型 Rust DSL、文档程序的提升与降级、单位与规则检查。' },
        { tier: '交换', name: 'cadio-exchange', loc: 19.5, role: 'STEP AP214/AP242、STL、3MF、DXF R12、SVG、glTF 2.0 与矢量 PDF 编解码。' },
        { tier: '视图', name: 'cadio-viewer', loc: 2.6, role: '与宿主无关的显示准备、相机、拾取、剖切、爆炸与图纸。' },
        { tier: '内核', name: 'cadio-kernel', loc: 94.6, role: 'B-Rep 求值、布尔、圆角、扫掠、放样、抽壳、修复、HLR、质量与壁厚查询。' },
        { tier: '模型', name: 'cadio-model', loc: 12.6, role: '拓扑、解析与 NURBS 几何、公差与文档程序。不依赖工作区内任何 Crate。' },
      ],
    },
    roadmap: {
      eyebrow: '演进路线',
      heading: '今天能做什么，接下来做什么。',
      lead: '每一项能力都有主干上的测试作证。内核做不到的地方，会用结构化拒绝明确告诉你。',
      stages: [
        {
          id: 'stage1',
          tab: '现在',
          title: '已验证基线',
          subtitle: '超越传统开源 CAD',
          status: '主干已验证',
          tone: 'pass' as const,
          items: [
            '纯 Rust STEP AP214/AP242 双向读写，支持 NURBS、PCURVE、颜色、层级装配与 Check-to-Clean 修复。',
            '曲面布尔（general_fuse）、边链与变半径圆角、曲面抽壳、3D RMF 扫掠、放样与直接面建模。',
            '2D 约束草图（直线、圆弧、样条、阵列、自由度提示）与跨文件关联子装配，自动计算 BOM。',
            '生产级 HLR 工程图纸——正交、剖视、局部放大与辅助视图——导出 DXF、SVG 与矢量 PDF。',
            '264 条强类型命令在 GPUI 桌面端、无头 CLI、Unix Socket 与 MCP 上全部验证。',
          ],
          boundary: '当前边界：超出已声明解析闭包的自由曲面布尔与任意面到面圆角，会返回结构化拒绝。',
        },
        {
          id: 'stage2',
          tab: '下一步',
          title: '现代 CAD 体验',
          subtitle: '对标 Shapr3D 与 Onshape',
          status: '推进中',
          tone: 'neutral' as const,
          items: [
            '同步推拉直接建模，局部编辑后自动重建相邻圆角。',
            'PBR 材质、IBL 影棚光照、SSAO 与锐利的轮廓抗锯齿。',
            '编译型 Rust 特征插件：强类型参数化齿轮、螺纹、型材与卡扣。',
            '多 SKU 配置表与基于 Git 的语义三方合并，不绑定云端。',
            '可选的 WASM + WebGPU 浏览器审阅，同时保持原生桌面性能优先。',
          ],
          boundary: '目标：单二进制的速度、Git 协作，加上顺手的日常建模体验。',
        },
        {
          id: 'stage3',
          tab: '远景',
          title: '工业级深度',
          subtitle: '迈向 SolidWorks / CATIA / NX',
          status: '长期规划',
          tone: 'muted' as const,
          items: [
            '面向数千份真实工业脏 STEP 数据的长尾修复与验证。',
            'Class-A G2/G3 曲面、变分光顺与斑马纹反射诊断。',
            '钣金、模具与铸件、焊件，以及完整的 ISO/ASME/GB GD&T 与 PMI。',
            '面向 1 万至 10 万+ 零件装配体的核外流式加载与 LOD 实例化，以及开放的 FEA/CAM 接口。',
          ],
          boundary: '全部建立在自主可控的纯 Rust B-Rep 基础之上。',
        },
      ],
    },
    quickstart: {
      eyebrow: '快速开始',
      heading: '几分钟，在本地跑起来。',
      lead: 'Apache-2.0 开源。按锁文件拉取一次依赖后，桌面端、CLI 与完整测试套件都可以离线运行。',
      copy: '复制',
      copied: '已复制',
      close: '关闭',
      viewGithub: '在 GitHub 上查看',
      readDocs: '阅读架构文档',
    },
    footer: {
      license: 'Apache-2.0 · ThinkSmart Systems 出品的独立纯 Rust CAD 技术栈。',
      family: 'ThinkSmart 的其他项目',
      links: {
        repo: '代码仓库',
        docs: '架构文档',
        mcp: 'MCP 快速入门',
        roadmap: '演进路线',
      },
    },
  },
} as const

export function dict() {
  return CONTENT[locale()]
}
