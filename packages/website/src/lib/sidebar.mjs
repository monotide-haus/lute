/**
 * The book's table of contents: Starlight's sidebar, and the order of the pages
 * in `/llms.txt` and `/llms-full.txt`.
 */
export const sidebar = [
  {
    label: "Getting Started",
    translations: { ko: "시작하기" },
    items: [
      { slug: "getting-started/installation" },
      { slug: "getting-started/first-scene" },
      { slug: "getting-started/connect-scenes" },
      { slug: "getting-started/learning-paths" },
      { slug: "getting-started/build-an-investigation" },
      {
        slug: "getting-started/build-a-town-game",
        label: "Build a town game",
        translations: { ko: "마을 게임 만들기" },
      },
      { slug: "getting-started/when-to-use" },
    ],
  },
  {
    slug: "reference/cheatsheet",
    label: "Cheatsheet",
    translations: { ko: "치트시트" },
  },
  {
    slug: "reference/diagnostics",
    label: "Diagnostics",
    translations: { ko: "진단 코드" },
  },
  {
    slug: "reference/reserved-names",
    label: "Reserved names",
    translations: { ko: "예약된 이름" },
  },
  {
    label: "Guides",
    translations: { ko: "가이드" },
    items: [
      { slug: "guides/multi-author" },
      { slug: "guides/porting-a-content-set" },
      { slug: "guides/coming-from-ink-yarn" },
    ],
  },
  {
    label: "Language",
    translations: { ko: "언어" },
    items: [
      { slug: "language/frontmatter-and-profiles" },
      { slug: "language/vocabulary" },
      { slug: "language/dialogue-and-cast" },
      { slug: "language/directives" },
      { slug: "language/branch-match-when" },
      { slug: "language/choices-and-hubs" },
      { slug: "language/timeline-and-property-tracks" },
      { slug: "language/components-and-extends" },
      { slug: "language/params" },
      { slug: "language/quests-and-scenes" },
      { slug: "language/lore-entries" },
      { slug: "language/beats" },
      { slug: "language/clock" },
      { slug: "language/imports" },
    ],
  },
  {
    label: "State & Logic",
    translations: { ko: "상태와 로직" },
    items: [
      { slug: "state/state-model" },
      { slug: "state/facts-and-datalog" },
      { slug: "state/cel" },
      { slug: "state/schemas" },
    ],
  },
  {
    label: "Connectivity",
    translations: { ko: "연결성" },
    items: [
      { slug: "connectivity/scene-graph" },
      { slug: "connectivity/reachability" },
      { slug: "connectivity/envelopes" },
    ],
  },
  {
    label: "Tooling",
    translations: { ko: "툴링" },
    items: [
      { slug: "tooling/cli" },
      {
        slug: "tooling/play",
        label: "Playing a story",
        translations: { ko: "스토리 플레이" },
      },
      {
        slug: "tooling/overviews",
        label: "Story overviews",
        translations: { ko: "스토리 개요" },
      },
      { slug: "tooling/runtime-contract" },
      {
        slug: "tooling/capability-permissions",
        label: "Capability permissions",
        translations: { ko: "기능 권한" },
      },
      {
        slug: "tooling/continuation-compiler",
        label: "Streaming continuation compiler",
        translations: { ko: "스트리밍 연속 컴파일러" },
      },
      { slug: "tooling/tracing" },
      { slug: "tooling/linting" },
      { slug: "tooling/providers-and-catalog" },
      { slug: "tooling/editors" },
      {
        slug: "tooling/ai-harness",
        label: "AI harness guide",
        translations: { ko: "AI 하니스 가이드" },
      },
    ],
  },
  {
    label: "Player",
    translations: { ko: "플레이어" },
    items: [
      { slug: "player/overview", translations: { ko: "개요" } },
      { slug: "player/getting-started", translations: { ko: "시작하기" } },
      { slug: "player/bindings", translations: { ko: "바인딩 레퍼런스" } },
      { slug: "player/custom-hosts", translations: { ko: "커스텀 호스트" } },
      { slug: "player/controls", translations: { ko: "컨트롤" } },
    ],
  },
  {
    label: "Plugin System",
    translations: { ko: "플러그인 시스템" },
    items: [
      { slug: "plugins/concepts" },
      { slug: "plugins/manifests" },
      { slug: "plugins/bridge" },
      { slug: "plugins/profiles" },
    ],
  },
  {
    label: "Examples",
    translations: { ko: "예제" },
    items: [{ slug: "examples/showcase" }, { slug: "examples/games" }],
  },
  {
    label: "Specification",
    translations: { ko: "스펙" },
    items: [{ slug: "spec/current" }, { slug: "spec" }],
  },
];
