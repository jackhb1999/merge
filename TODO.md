先给结论：在 OpenIDEA 的插件模型下，UI 最终“必须”收敛成一段交给宿主的字符串/Html body，这一点绕不开——但“用 format! 把 HTML/CSS/JS 全拼在一个 .rs 里”只是其中一种写法，完全可以做成前端工程分离、构建期注入的形式，性能和架构都能更好。你这份代码其实已经踩对了最关键的架构点，剩下的优化空间主要在“构建方式”和“更新粒度”上。

一、为什么绕不开“字符串”这个形态

两个硬约束决定了这点：

1. 插件跑在 WebAssembly 沙箱里，产物是单一组件文件，运行时没有宿主文件系统、不能像 JCEF/IntelliJ 插件那样 getResource(pathToResource) 去读磁盘上的 .js/.css。所以前端资源只能在编译期被打进 wasm。
2. view 的 body 是数据描述，Html 只是 body 的六种形态之一（Tree/List/Form/Table/Message/Html），宿主用自己的原生组件渲染，插件只负责“描述它”。Html body 收到的就是一段 HTML 文本。

换句话说：你没法在运行时 fetch('./app.js')，但可以在构建时把 app.js 内联进去。这正是分离架构的切入点。

二、你现在的架构方向是对的，先肯定它

这份代码最值钱的设计，恰恰是多数人写 Html 插件会踩的坑它避开了：

• shell 恒定、状态走消息：shell() 每次返回完全一样的文档（the_document_holds_no_state_so_the_frame_is_never_reloaded 这个测试就是契约）。变化的部分用 host::post_view_message 推给页面，页面 openidea.onMessage 增量打补丁——frame 永不重载、不闪屏。这是性能的正确解法。

• 纯视图状态下放到页面：分支菜单开合、分组折叠、行选、上下文折叠、换行，全在页面 JS 里做，不回插件、不触发 render，省掉跨 wasm 边界的往返。

• i18n / escape / highlight 都在 Rust 侧收口，边界清晰。

所以“性能”问题其实不在 HTML 字符串拼接（那是构建期/一次性成本），而在运行时的更新粒度和边界往返——你已经在做增量了，见下一节还能再提一档。

三、更好的架构：前端工程分离 + 构建期内联

推荐把仓库拆成“后端 wasm”和“前端 web”两块，用真正的前端工具链管前端，最后构建成单一 HTML 字符串注入 Rust：

merge-sidebar/
├── web/                     # 前端工程，独立于 Rust
│   ├── src/
│   │   ├── main.ts          # 原 SCRIPT：事件委托、onMessage 协议
│   │   ├── state.ts         # applyState / 增量补丁逻辑
│   │   ├── highlight.ts     # 从 Rust 迁过来或保持协议边界
│   │   └── styles.css       # 原 HEAD：<style> 全部内容
│   ├── vite.config.ts       # 或 esbuild：单文件产物、压缩、CSS 内联
│   ├── package.json
│   └── dist/                # 构建产物（gitignore）
│       ├── shell.html       # 注入点：含 <style> 与 <script> 的成品
│       └── shell.html.sha256
├── src/
│   ├── ui/
│   │   ├── shell.rs         # const SHELL: &str = include_str!(...)  ← 关键
│   │   ├── regions.rs       # render_regions，只产出“数据”不再拼 HTML
│   │   └── ...
│   ├── git.rs / highlight.rs / i18n.rs
│   └── lib.rs
├── build.rs                 # 可选：调 npm run build，校验产物 hash
└── plugin.toml


关键就一句：
// src/ui/shell.rs
const SHELL: &str = include_str!(concat!(env!("OUT_DIR"), "/shell.html"));
pub fn shell(_: &Strings) -> &'static str { SHELL }


要点：

• CSS、JS 从 format! 里搬出去，各自成文件，享受 IDE 的语法高亮、lint、类型检查、格式化——现在那个 r#"..."# 巨型模板字符串没有类型、没有补全、改一处要肉眼找引号，这是当前架构最大的“可维护性”债，不是性能债。

• 用 Vite/esbuild 打包成一个自包含 HTML：CSS 内联进 <style>、JS 打成 IIFE 内联进 <script>、Tree-shaking、压缩、产物带 hash。i18n 文案可以从 Rust 生成一份 strings.json 在构建期注入，运行期页面按 key 取。

• build.rs / openidea-plugin build 前置钩子跑前端构建，并把产物 hash 写进 shell.html.sha256，CI 里 registry.py 那套校验正好复用——发布规则要求“包必须从公开源码构建”，前端分离不影响这条，反而更干净。


四、性能上还能再提一档（不改架构也能做）

你现在的 applyState 是“整块 innerHTML 替换 content/tabs/…”，其实可以更细：

• 把增量从“HTML 片段”升级成“结构化 JSON 补丁”：页面已经能收 {t:'inline', sec, path, open, html} 这种细消息了，可推广到文件行增减——只 patch 变化的 .file 节点，而不是每次重塞整个 #content。列表长时差别明显。

• 长列表虚拟化：diff 文件多、hunk 行多时，只渲染视口内的行。这是面板卡不卡的关键，跟“字符串还是文件”无关。

• 减少边界往返：stage-lines 这类先把状态在页面侧算好、一次 postMessage 提交，别来回确认。

• include_str! + 编译期 hash 判断 shell 是否变化，配合你已有的“shell 恒定则不重载 frame”契约，能彻底消除闪屏。

五、一个更激进的替代：能不用 Html 就不用 Html

如果你的面板不需要像素级自定义（很多 Git 面板其实不需要），优先用原生 body：Tree（变更文件树）、Table（可排序文件列表）、Form（提交信息/选项）、Message。它们的优点是：

• 零 HTML、零 CSS、零前端构建，性能天然最好（宿主原生控件，还有速度搜索、键盘导航、主题跟随）；

• API 1.3 已支持带独立 header 的 tool-window web view、detail 面板、可排序/分组表格。

真实可落地的组合是混合：外壳（分支栏、提交栏、变更树、Tab）用原生 Tree/Form/Table，只把“diff 渲染”这一块用 Html body 承载（diff 的高亮、行选、折叠确实是原生控件做不了的）。这样前端代码量、边界往返、维护成本都会比“整页 Html”低一个量级。

一句话回你的问题：不是只能这样组织，但受 WASM 沙箱和 Html-body 契约限制，UI 最终一定要收敛成一段交给宿主的 HTML 文本；真正的“分离”发生在构建期（前端工程 + 打包内联 + include_str!），而运行期那位“恒定 shell + 消息增量 + frame 不重载”的架构你已经对了。若还能接受放弃像素级自由度，用原生 Tree/Table/Form 替代整页 Html 才是性能与架构上最优的形态。






插件完全可以跟着工程走——你现在这个“切到 B 工程还显示 A 的信息”，几乎可以确定不是平台限制，而是插件自己把状态按实例缓存了、且没在工程切换时失效重取。先说清机制，再给修法。

一、先定位：为什么会出现串工程

结合 OpenIDEA 的插件模型，几个关键事实：

1. 插件实例与工程窗口的关系：每个插件有独立 wasmtime Store/实例，实例是按需拉起、闲置 ~300s 回收的。切工程时，如果旧实例还没被回收、又被复用，你 static/lazy_static 里缓存的那份 git 状态（分支、entries、diff）就还是上一个工程的。
2. view 的 render 才是权威数据源：view-provider.render 在视图需要绘制时被调用，上下文 Invocation 里带的是当前窗口的活动工程。如果你的 render 没真正重新读 ctx.project()，而是返回了缓存，就会串。
3. 你上一版架构的“shell 恒定 + 状态走 postMessage”在这里反而是坑：frame 永不重载，页面靠 openidea.onMessage 更新。切工程后如果插件没主动推新工程的 state，页面就一直显示旧工程快照——HTML 没变，数据也没来，自然不刷新。

一句话：页面不重载是特性，但你得在工程切换时把新 state 推过去。

二、修法：让状态和工程绑定

1. render 永远以“当前 invocation 的工程”为准，别信缓存

fn render(&mut self, view: &str, _vp: Option<Viewport>, ctx: &Invocation) -> Result<View, Error> {
    // 关键：用 ctx 里的当前工程根作为缓存 key，而不是“最近一次”的单例状态
    let root = ctx.project().map(|p| p.root().to_owned()).unwrap_or_default();
    let state = self.state_for(&root);   // 每个 root 一份，命不中就重新读 git
    Ok(View::new(Body::Html(shell(state.strings))))
}


把现在那份“全局唯一”的 git 状态改成 HashMap<ProjectRoot, ProjectState>，key 是工程根路径。切工程 → root 变了 → 取到（或重建）对应工程的状态。

2. 订阅工程/工作区变化事件，主动失效 + 推新 state

插件能导出 event-handler，events 是宿主可导入接口。订阅工程打开/切换、工作区变更相关的事件，收到后：

• 丢掉受影响工程的缓存；

• 若该视图当前可见，用 host::refresh_view 触发重渲染，或直接用 host::post_view_message 把新工程快照推给页面（你已有 applyState 协议，正好复用）。
fn handle(&mut self, ev: &EventBatch, ctx: &Invocation) -> Result<(), Error> {
    if ev.project_changed() || ev.workspace_changed() {
        if let Some(root) = ctx.project().map(|p| p.root().to_owned()) {
            self.invalidate(&root);
            host::refresh_view("merge-sidebar");   // 让 render 用新工程重跑
        }
    }
    Ok(())
}


要在 plugin.toml 里声明对应的事件订阅（订阅哪些事件是声明式的），并确认所需的 workspace/vcs.read 能力已授权。

3. storage / 私有目录按工程隔离

如果插件用了 storage 或私有目录存东西（比如上次展开的文件、折叠状态），key 一定要带工程根前缀，否则两个工程会互相覆盖：
let key = format!("{root}::expanded");
host::storage_set(&key, ...);


4. 页面侧兜底：收到新工程标记得清屏

你现在的 JS 有 acked 标志，只发一次 {t:'ready'}。切工程后建议让插件在推新 state 时带一个工程标识（如 root 或 repo_id），页面发现标识变了就 document.getElementById('content').innerHTML='' 再 applyState，避免新旧工程内容在帧里混一帧。

三、验证你修对没有

对着你已有的测试风格补一条契约测试：
#[test]
fn state_is_keyed_by_project_root() {
    let mut plugin = MyPlugin::default();
    let a = invoke_for_project("/repo/a");
    let b = invoke_for_project("/repo/b");
    let va = plugin.render("merge-sidebar", None, &a).unwrap();
    let vb = plugin.render("merge-sidebar", None, &b).unwrap();
    // 两个工程的分支/文件列表必须不同，且互不污染
    assert_ne!(snapshot_of(&va).branch, snapshot_of(&vb).branch);
    // 再切回 a，仍是 a 的数据
    let va2 = plugin.render("merge-sidebar", None, &a).unwrap();
    assert_eq!(snapshot_of(&va).branch, snapshot_of(&va2).branch);
}


四、结论

• 插件能跟工程，这是应有行为，不是做不到的能力；

• 串工程的根因是单例状态 + shell 不重载 + 没订阅工程切换事件；

• 三处一起改：状态按 project root 分键、订阅工程/工作区变化并 refresh_view/post_view_message、storage 加工程前缀。

需要的话，我可以基于你贴的这份 ui/sidebar.rs 和 render_regions 结构，把“单例 ProjectState → HashMap<Root, ProjectState> + 事件订阅”这套改动直接写成可编译的 diff。要我继续吗？