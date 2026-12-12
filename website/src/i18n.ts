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
just agent-demo  # worked agent example`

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
    document.title = next === 'zh' ? 'CADIO — 为人与智能体设计的三维 CAD' : 'CADIO — 3D CAD for people and agents'
  }
  setLocaleSignal(next)
}

export function toggleLocale() {
  setLocale(locale() === 'en' ? 'zh' : 'en')
}

export const CONTENT = {
  en: {
    metaTitle: 'CADIO — Engineering, computed',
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
        s3: 'Drawings',
        workbench: 'Try wall thickness',
      },
      s1: {
        headline: 'Engineering, computed',
        body: 'An open-source CAD kernel written in Rust. Model in code, review in Git, and let agents run the same commands you do.',
      },
      s2: {
        kicker: 'Engineering Model',
        headline: 'Every view reads from one model',
        body: 'Parts, assembly instances, the BOM and 2D drawings all point at the same topology. Edit a face and the drawing and BOM update with it.',
      },
      s3: {
        kicker: 'Drawings and export',
        headline: 'From model to drawing to file',
        body: 'Hidden-line drawings stay linked to the model. Export STEP AP214/AP242, 3MF, STL, DXF, SVG or PDF, all written in Rust.',
        cta: 'Try the live model',
      },
    },
    workbench: {
      eyebrow: 'Live model',
      heading: 'Drag the wall thickness',
      lead: 'The Rust source, the Git diff, the section and the mass below all come from one parameter. Go under 1.5 mm and the MinWall rule rejects the part.',
      wallLabel: 'Wall thickness',
      wallHint: 'The rule fails below 1.5 mm',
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
        statusFail: 'Rejected · wall too thin',
      },
    },
    mcp: {
      eyebrow: 'For agents',
      heading: 'Built for coding agents',
      lead: 'Cadio runs as a stdio MCP server for Claude Code, Cursor, Codex and Antigravity. Each call returns measured geometry, or a typed error when the kernel can’t do what was asked.',
      configTitle: 'Connect your agent',
      responseLabel: 'Kernel response',
      notePrefix: 'The same 264 commands are available in the desktop app, the CLI (',
      noteMid1: '), over a Unix socket (',
      noteMid2: ') and over MCP (',
      noteSuffix: ').',
      steps: [
        {
          id: 'clash',
          label: 'Inspect clash',
          cmd: 'observe.clash { target: "housing_base", tool: "top_lid" }',
          status: 'Clash: 3,526.6 mm³ overlap',
          tone: 'fail' as const,
          summary: 'The kernel computes the exact overlap between the lid flange and the internal boss.',
        },
        {
          id: 'patch',
          label: 'Propose patch',
          cmd: 'doc.set_parameter { name: "wall_mm", value: 2.4 }\ndoc.place { id: "top_lid", z: 32.0 }',
          status: 'Patch staged against sha256:9f4a…c21e',
          tone: 'neutral' as const,
          summary: 'Edits come back as a patch against a specific revision, so an agent can’t overwrite your changes.',
        },
        {
          id: 'verify',
          label: 'Verify',
          cmd: 'observe.clash { target: "housing_base", tool: "top_lid" }\nobserve.report',
          status: '0 clashes, closed manifold, ready for STEP',
          tone: 'pass' as const,
          summary: 'Shells are closed, edges are manifold, and the mass and wall rules pass before anything is exported.',
        },
      ],
      rig: {
        fig: 'Fig. 1',
        title: 'Clash metrology rig',
        hint: 'Pick a step to move the lid and the dial',
      },
    },
    channels: {
      eyebrow: 'Four entry points',
      heading: 'One command set, four ways in',
      lead: 'The desktop app, the CLI, the Unix socket and the MCP server all call the same command registry. Pick a cartridge in the figure: the stroke, the stamp and the digest are the same every time.',
      figure: {
        fig: 'Fig. 2',
        title: 'Channel press',
        aria: 'A press with four channel cartridges on one carriage, stamping the same workpiece',
        hint: 'Same ram, same part',
        indexing: 'indexing…',
        pickerLabel: 'Channel',
        names: ['Desktop', 'CLI', 'Socket', 'MCP'],
      },
      items: [
        {
          channel: 'Desktop',
          role: 'Mechanical and hardware engineers',
          desc: 'Model in the native desktop app (GPUI + wgpu). The Rust DSL, mates and HLR drawings update as you work.',
          cmd: 'just ui',
        },
        {
          channel: 'MCP',
          role: 'Coding agents',
          desc: 'Give Claude Code, Cursor, Codex or Antigravity 264 typed B-Rep tools. Edits arrive as patches you can review.',
          cmd: 'cadio mcp --headless --allow "$PWD"',
        },
        {
          channel: 'CLI',
          role: 'CI pipelines',
          desc: 'Rebuild models headlessly, fail the build on MinWall, mass or fit rules, and export STEP, 3MF or PDF.',
          cmd: 'cadio run examples/benchmarks/nema17_bracket.cadio',
        },
      ],
    },
    trust: {
      eyebrow: 'Local-first',
      heading: 'Runs on your machine',
      lead: 'Geometry is computed locally. There’s no cloud kernel and no plugin host, and nothing in the stack comes from a commercial CAD vendor.',
      pillars: [
        {
          title: 'Works offline',
          body: 'Fetch crates once; after that, modeling, tests and export run without a network. STEP files and drawings stay on your machine.',
        },
        {
          title: 'Safe Rust, Apache-2.0',
          body: '~251k lines across six crates, unsafe_code denied in every one, 1,887 tests. No C++ kernel, no OCCT.',
        },
        {
          title: 'Text files in Git',
          body: 'Models are Rust source or plain-text # cadio-document 2 files. Diff, branch and review them like code.',
        },
        {
          title: 'Typed errors',
          body: 'An operation the kernel doesn’t support returns KernelError::Unsupported instead of an approximate result.',
        },
      ],
      compareCaption: 'Architecture comparison',
      columns: ['', 'CADIO', 'Cloud CAD', 'Desktop CAD + AI plugin'],
      rows: [
        ['Where geometry runs', 'Your machine, in Rust', 'A remote GPU, streamed to you', 'A closed C++ desktop app'],
        ['Source of truth', 'Rust DSL and text documents', 'A proprietary cloud script', 'Binary files'],
        ['Agent access', '264 typed commands (app, CLI, MCP)', 'A cloud API or built-in chat', 'Host macros and UI hooks'],
        ['License', 'Apache-2.0, no telemetry', 'SaaS subscription', 'Seat license plus vendor PDM'],
      ],
    },
    architecture: {
      eyebrow: 'Architecture',
      heading: 'Six crates, all Rust',
      lead: '~251k lines of safe Rust and 1,887 tests. Each crate depends only on the ones below it, down to the shared Engineering Model.',
      locLabel: 'lines',
      note: 'Exchange and Viewer don’t depend on each other, and no core crate depends on a UI toolkit.',
      crates: [
        { tier: 'Shell', name: 'cadio-app', loc: 96.8, role: 'Desktop app (GPUI + wgpu), the 264-command registry, the CLI, the Unix socket and the MCP bridge.' },
        { tier: 'Front end', name: 'cadio-design', loc: 25.6, role: 'Typed Rust DSL, conversion to and from Document Programs, unit and rule checks.' },
        { tier: 'Exchange', name: 'cadio-exchange', loc: 19.5, role: 'Readers and writers for STEP AP214/AP242, STL, 3MF, DXF R12, SVG, glTF 2.0 and PDF.' },
        { tier: 'Viewer', name: 'cadio-viewer', loc: 2.6, role: 'Display preparation, camera, picking, section and explode views, drawing sheets.' },
        { tier: 'Kernel', name: 'cadio-kernel', loc: 94.6, role: 'B-Rep evaluation, booleans, fillets, sweeps, lofts, shell, healing, HLR, mass and wall queries.' },
        { tier: 'Model', name: 'cadio-model', loc: 12.6, role: 'Topology, analytic and NURBS geometry, tolerances and the Document Program. No dependencies inside the workspace.' },
      ],
    },
    roadmap: {
      eyebrow: 'Roadmap',
      heading: 'What works now, and what’s next',
      lead: 'Everything under Today is covered by tests on main. Where the kernel stops, it returns a typed error.',
      stages: [
        {
          id: 'stage1',
          tab: 'Today',
          title: 'Verified on main',
          subtitle: 'Past what open-source CAD usually covers',
          status: 'Tested',
          tone: 'pass' as const,
          items: [
            'STEP AP214/AP242 import and export with NURBS, PCURVEs, colors, assemblies and Check-to-Clean healing.',
            'Curved booleans (general_fuse), edge-chain and variable fillets, curved shell, 3D RMF sweeps, lofts and direct face edits.',
            'Constrained 2D sketches (lines, arcs, splines, patterns, DOF hints) and linked sub-assemblies across files with a computed BOM.',
            'HLR drawing sheets with ortho, section, detail and auxiliary views, exported to DXF, SVG and PDF.',
            'All 264 commands tested in the desktop app, the CLI, over the Unix socket and over MCP.',
          ],
          boundary:
            'Not yet supported: free-form booleans and arbitrary face-to-face blends outside the documented analytic cases. These return typed errors.',
        },
        {
          id: 'stage2',
          tab: 'Next',
          title: 'Everyday modeling',
          subtitle: 'Closer to Shapr3D and Onshape',
          status: 'In progress',
          tone: 'neutral' as const,
          items: [
            'Push-pull direct modeling that rebuilds nearby fillets automatically.',
            'PBR materials, studio lighting, SSAO and clean silhouette anti-aliasing.',
            'Feature plugins written in Rust: parametric gears, threads, extrusions and snap-fits.',
            'Configuration tables for product variants, and three-way merge of CAD documents in Git.',
            'Optional review in the browser through WASM and WebGPU. The native app stays the priority.',
          ],
          boundary: 'Goal: quick everyday modeling in a single native binary, with Git for collaboration.',
        },
        {
          id: 'stage3',
          tab: 'Later',
          title: 'Industrial depth',
          subtitle: 'Toward SolidWorks, CATIA and NX',
          status: 'Planned',
          tone: 'muted' as const,
          items: [
            'Healing for messy real-world STEP files, tested against thousands of industrial samples.',
            'Class-A G2/G3 surfacing, fairing and zebra stripe analysis.',
            'Sheet metal, molds and castings, weldments, and full ISO/ASME/GB GD&T and PMI.',
            'Streaming and LOD instancing for assemblies of 10k to 100k+ parts, plus open FEA and CAM interfaces.',
          ],
          boundary: 'All on the same pure-Rust B-Rep foundation.',
        },
      ],
    },
    quickstart: {
      eyebrow: 'Get started',
      heading: 'Run it locally',
      lead: 'Apache-2.0. Fetch crates once with the committed lockfile, then the desktop app, the CLI and the test suite run offline.',
      copy: 'Copy',
      copied: 'Copied',
      close: 'Close',
      viewGithub: 'Open on GitHub',
      readDocs: 'Read the architecture',
    },
    footer: {
      license: 'Apache-2.0 · Built by ThinkSmart Systems',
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
      roadmap: '路线图',
      quickstart: '快速开始',
      langToggle: 'EN',
    },
    scenes: {
      scroll: '向下滚动',
      railLabel: '章节导航',
      rail: {
        s1: '概览',
        s2: '同一个模型',
        s3: '工程图',
        workbench: '试调壁厚',
      },
      s1: {
        headline: '可计算的工程几何',
        body: '用 Rust 写成的开源 CAD 内核：在代码里建模，在 Git 里评审，Agent 也能调用和你一样的命令',
      },
      s2: {
        kicker: '工程模型',
        headline: '所有视图都来自同一个模型',
        body: '零件、装配实例、BOM 和 2D 工程图指向同一套拓扑，改一个面，图纸和 BOM 跟着更新',
      },
      s3: {
        kicker: '工程图与导出',
        headline: '从模型到图纸，再到文件',
        body: '消隐工程图和模型保持关联，可以导出 STEP AP214/AP242、3MF、STL、DXF、SVG 和 PDF，全部用 Rust 实现',
        cta: '试试实时模型',
      },
    },
    workbench: {
      eyebrow: '实时模型',
      heading: '拖一下壁厚试试',
      lead: '下面的 Rust 源码、Git Diff、截面和质量都由同一个参数算出来，壁厚低于 1.5 mm 时，MinWall 规则会拒绝这个零件',
      wallLabel: '壁厚',
      wallHint: '低于 1.5 mm 规则不通过',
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
      heading: '为编程 Agent 设计',
      lead: 'Cadio 以 stdio MCP 服务的形式接入 Claude Code、Cursor、Codex 和 Antigravity，每次调用都返回实测的几何数据，内核做不到的操作会返回带类型的错误',
      configTitle: '接入你的 Agent',
      responseLabel: '内核返回',
      notePrefix: '同样的 264 条命令，在桌面应用、CLI（',
      noteMid1: '）、Unix Socket（',
      noteMid2: '）和 MCP（',
      noteSuffix: '）里都能用',
      steps: [
        {
          id: 'clash',
          label: '干涉检测',
          cmd: 'observe.clash { target: "housing_base", tool: "top_lid" }',
          status: '检测到干涉：重叠 3,526.6 mm³',
          tone: 'fail' as const,
          summary: '内核精确计算上盖法兰和内部凸台的重叠体积',
        },
        {
          id: 'patch',
          label: '提交补丁',
          cmd: 'doc.set_parameter { name: "wall_mm", value: 2.4 }\ndoc.place { id: "top_lid", z: 32.0 }',
          status: '补丁已基于 sha256:9f4a…c21e 暂存',
          tone: 'neutral' as const,
          summary: '修改以补丁形式返回，并绑定到具体版本，Agent 不会覆盖你的改动',
        },
        {
          id: 'verify',
          label: '复检',
          cmd: 'observe.clash { target: "housing_base", tool: "top_lid" }\nobserve.report',
          status: '0 干涉，闭合流形，可以导出 STEP',
          tone: 'pass' as const,
          summary: '导出之前，闭壳、流形边、质量和壁厚规则都已检查通过',
        },
      ],
      rig: {
        fig: 'Fig. 1',
        title: '干涉计量台',
        hint: '切换步骤，上盖和百分表会跟着动',
      },
    },
    channels: {
      eyebrow: '四个入口',
      heading: '一套命令，四个入口',
      lead: '桌面应用、CLI、Unix Socket 和 MCP 调用的是同一个命令注册表，在图里换一个卡座试试，冲程、压印和最终的摘要每次都一样',
      figure: {
        fig: 'Fig. 2',
        title: '通道冲压台',
        aria: '一台四工位冲压台：四个通道卡座装在同一滑台上，冲压同一个工件',
        hint: '同一根冲杆，同一个工件',
        indexing: '换位中…',
        pickerLabel: '通道',
        names: ['桌面应用', 'CLI', 'Socket', 'MCP'],
      },
      items: [
        {
          channel: '桌面应用',
          role: '机械与硬件工程师',
          desc: '在原生桌面应用（GPUI + wgpu）里建模，Rust DSL、装配配合和 HLR 工程图随操作实时更新',
          cmd: 'just ui',
        },
        {
          channel: 'MCP',
          role: '编程 Agent',
          desc: '给 Claude Code、Cursor、Codex 或 Antigravity 提供 264 个强类型 B-Rep 工具，修改以可审阅的补丁返回',
          cmd: 'cadio mcp --headless --allow "$PWD"',
        },
        {
          channel: 'CLI',
          role: 'CI 流水线',
          desc: '无头重建模型，用 MinWall、质量和配合规则卡住构建，导出 STEP、3MF 或 PDF',
          cmd: 'cadio run examples/benchmarks/nema17_bracket.cadio',
        },
      ],
    },
    trust: {
      eyebrow: '本地优先',
      heading: '在你自己的电脑上运行',
      lead: '几何计算全部在本地完成，没有云端内核，也没有插件宿主，整个技术栈里没有任何商业 CAD 厂商的代码',
      pillars: [
        {
          title: '可以离线',
          body: '拉取一次依赖后，建模、测试和导出都不需要联网，STEP 文件和图纸不会离开本机',
        },
        {
          title: '安全 Rust，Apache-2.0',
          body: '六个 Crate 共约 25.1 万行，全部禁用 unsafe_code，1,887 个测试，不依赖 C++ 内核或 OCCT',
        },
        {
          title: '文本文件，放进 Git',
          body: '模型是 Rust 源码或纯文本的 # cadio-document 2 文件，可以像代码一样 Diff、分支和评审',
        },
        {
          title: '带类型的错误',
          body: '内核不支持的操作会返回 KernelError::Unsupported，而不是给一个近似结果',
        },
      ],
      compareCaption: '架构对比',
      columns: ['', 'CADIO', '云端 CAD', '桌面 CAD + AI 插件'],
      rows: [
        ['几何在哪算', '你的电脑上，用 Rust', '远端 GPU，画面串流给你', '闭源 C++ 桌面软件'],
        ['模型存成什么', 'Rust DSL 和文本文档', '专有云端脚本', '二进制文件'],
        ['Agent 怎么接入', '264 条强类型命令（应用、CLI、MCP）', '云 API 或内置聊天', '宿主宏和 UI 钩子'],
        ['授权', 'Apache-2.0，无遥测', 'SaaS 订阅', '席位授权，加厂商 PDM'],
      ],
    },
    architecture: {
      eyebrow: '系统架构',
      heading: '六个 Crate，全部是 Rust',
      lead: '约 25.1 万行安全 Rust，1,887 个测试，每个 Crate 只依赖它下面的层，最底层是共享的工程模型',
      locLabel: '行',
      note: 'Exchange 和 Viewer 互不依赖，核心 Crate 都不依赖 UI 工具包',
      crates: [
        { tier: '外壳', name: 'cadio-app', loc: 96.8, role: '桌面应用（GPUI + wgpu）、264 条命令的注册表、CLI、Unix Socket 和 MCP 桥接' },
        { tier: '前端', name: 'cadio-design', loc: 25.6, role: '强类型 Rust DSL，与文档程序互相转换，单位和规则检查' },
        { tier: '交换', name: 'cadio-exchange', loc: 19.5, role: 'STEP AP214/AP242、STL、3MF、DXF R12、SVG、glTF 2.0 和 PDF 的读写' },
        { tier: '视图', name: 'cadio-viewer', loc: 2.6, role: '显示数据准备、相机、拾取、剖切和爆炸视图、图纸' },
        { tier: '内核', name: 'cadio-kernel', loc: 94.6, role: 'B-Rep 求值、布尔、圆角、扫掠、放样、抽壳、修复、HLR、质量和壁厚查询' },
        { tier: '模型', name: 'cadio-model', loc: 12.6, role: '拓扑、解析与 NURBS 几何、公差和文档程序，不依赖工作区里的其他 Crate' },
      ],
    },
    roadmap: {
      eyebrow: '路线图',
      heading: '已经能做的，和接下来要做的',
      lead: '“现在”一栏的内容都有主干上的测试覆盖，内核不支持的操作会返回带类型的错误',
      stages: [
        {
          id: 'stage1',
          tab: '现在',
          title: '主干已验证',
          subtitle: '超出一般开源 CAD 的覆盖范围',
          status: '已测试',
          tone: 'pass' as const,
          items: [
            'STEP AP214/AP242 导入导出，支持 NURBS、PCURVE、颜色、装配层级和 Check-to-Clean 修复',
            '曲面布尔（general_fuse）、边链圆角和变半径圆角、曲面抽壳、3D RMF 扫掠、放样和直接面编辑',
            '2D 约束草图（直线、圆弧、样条、阵列、自由度提示），跨文件关联子装配，自动计算 BOM',
            'HLR 工程图纸，包含正交、剖视、局部放大和辅助视图，可导出 DXF、SVG 和 PDF',
            '264 条命令在桌面应用、CLI、Unix Socket 和 MCP 上全部测试通过',
          ],
          boundary: '暂不支持：已声明解析范围之外的自由曲面布尔和任意面到面圆角，这些操作会返回带类型的错误',
        },
        {
          id: 'stage2',
          tab: '下一步',
          title: '日常建模',
          subtitle: '向 Shapr3D 和 Onshape 靠近',
          status: '进行中',
          tone: 'neutral' as const,
          items: [
            '推拉式直接建模，自动重建相邻的圆角',
            'PBR 材质、影棚光照、SSAO 和干净的轮廓抗锯齿',
            '用 Rust 写的特征插件：参数化齿轮、螺纹、型材和卡扣',
            '产品变体配置表，以及在 Git 里对 CAD 文档做三方合并',
            '可选的浏览器审阅（WASM + WebGPU），原生应用仍然优先',
          ],
          boundary: '目标：在单个原生二进制里完成顺手的日常建模，用 Git 协作',
        },
        {
          id: 'stage3',
          tab: '以后',
          title: '工业级深度',
          subtitle: '向 SolidWorks、CATIA 和 NX 靠近',
          status: '计划中',
          tone: 'muted' as const,
          items: [
            '修复真实世界里各种不规范的 STEP 文件，用数千个工业样本测试',
            'Class-A G2/G3 曲面、光顺和斑马纹分析',
            '钣金、模具与铸件、焊件，以及完整的 ISO/ASME/GB GD&T 和 PMI',
            '1 万到 10 万以上零件装配体的流式加载和 LOD 实例化，开放 FEA 和 CAM 接口',
          ],
          boundary: '全部建立在同一套纯 Rust B-Rep 基础上',
        },
      ],
    },
    quickstart: {
      eyebrow: '快速开始',
      heading: '在本地跑起来',
      lead: 'Apache-2.0 开源，用仓库里的锁文件拉取一次依赖，之后桌面应用、CLI 和测试套件都能离线运行',
      copy: '复制',
      copied: '已复制',
      close: '关闭',
      viewGithub: '在 GitHub 上查看',
      readDocs: '阅读架构文档',
    },
    footer: {
      license: 'Apache-2.0 · ThinkSmart Systems 出品',
      family: 'ThinkSmart 的其他项目',
      links: {
        repo: '代码仓库',
        docs: '架构文档',
        mcp: 'MCP 快速入门',
        roadmap: '路线图',
      },
    },
  },
} as const

export function dict() {
  return CONTENT[locale()]
}

export const t = (en: string, zh: string) => locale() === 'zh' ? zh : en
