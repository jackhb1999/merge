
可行性研究：

https://github.com/l0ng-ai/openidea-plugins 做openidea插件
可以有单独侧边栏，可以读到当前项目的git比如当前的工作区、暂存区


一、独立侧边栏（工具窗口）：可以

OpenIDEA 里侧边栏叫 view / tool window。你声明一个 view，注册进插件即可：

• 视图是纯数据描述：一个 toolbar + 一个 body（Tree / List / Form / Table / Message / Html 之一）+ 状态栏；IDE 用自己的原生组件（主题、键盘、速度搜索）来渲染。

• 在 plugin.toml 里声明 view，并挂上 on-view: 激活；代码里实现 openidea_plugin::views::Views 的 render（返回视图）和 handle（响应按钮、展开、表单、表格等 ViewEvent），用 host::refresh_view 刷新。

• API 1.3 进一步增强了这块：带独立 header 的 tool-window web view、detail 面板、可排序表格、分组视图，以及插件提供的 content/log 编辑器标签页。

一句话：想做带树形变更列表、按钮、详情面板的自定义 Git 侧边栏，现有 view 体系够用（Tree/Table/Form + Html 细节面板）。

二、读当前项目的 Git 状态（工作区 / 暂存区）：可以，但要走能力授权

插件能“读写 git 仓库”，关键接口是：

• host::pending_commit()（需要 vcs.read 能力，API 1.3）：返回“此刻 Commit 会提交什么”——逐文件给出 repository、path、status，以及仅针对已勾选/已包含变更的 git diff（相对 HEAD）。这正好覆盖你要的：

  • 工作区改动（未暂存 + 已暂存的变更文件及其状态：新增/修改/重命名/未跟踪）；

  • 暂存区内容（哪些文件被勾选、对应 diff 块）。

• 另外可配合 Project::find_files（project.read，遵循 .gitignore）拿文件清单，以及 Project::run_process（process.run 能力，仅限授权的程序、在项目根目录运行）直接调 git status/git diff 拿更底层信息。

• 提交流程层面，插件还能通过 [[contributes.menus]] 的 menu = "commit.message" 往 Commit 面板塞按钮，参与提交工作流。

注意：这些能力必须在 plugin.toml 里显式声明（vcs.read、project.read、process.run 等），且运行在沙箱内——project.read 默认只限项目根目录，process.run 只能跑你声明并授权的那个程序，网络请求要走 net: 白名单。发布到社区仓库时，README 还必须说明每个 network:/process: 高风险能力“为什么需要”。

三、给你一个落地骨架

# plugin.toml（节选）
name = "alice.git-sentinel"
engines.openidea = "^1.3"          # 用到 pending_commit / tool-window 增强

[[contributes.views]]
id = "git-sentinel"
on-view = "activate"

# 声明所需能力
capabilities = { vcs.read = true, project.read = true }

impl Views for GitSentinel {
    fn render(&mut self, view: &str, _vp: Option<Viewport>, _ctx: &Invocation) -> Result<View, Error> {
        let pending = host::pending_commit()?;   // 拿到工作区+暂存区
        let items = pending.files.iter().map(|f| {
            TreeItem::new(&f.path, format!("{} · {}", f.path, f.status)).expandable(true)
        }).collect();
        Ok(View::new(Body::Tree(items))
            .button(Button::new("refresh", "Refresh").icon("refresh")))
    }
    fn handle(&mut self, _v: &str, ev: ViewEvent, _c: &Invocation) -> Result<(), Error> {
        if matches!(ev, ViewEvent::Activate | ViewEvent::Button(ref b) if b.id == "refresh") {
            host::refresh_view("git-sentinel");
        }
        Ok(())
    }
}


四、两点提醒

1. API 仍是 Preview：官方插件版本号都还是 0.x，openidea:plugin@1.x 在宣布稳定前接口可能变，engines.openidea 要锁好版本；OpenIDEA 会装“能加载的最新版本”，旧版用户拿旧插件。
2. Git 状态别的渠道：内置 IDE 本身已有 Local Changes / Commit（含 v0.1.46 起的暂存区模式）、Worktrees、Git Log 等面板，你的插件是在此之上做“定制视图/定制流程”，而不是替代它。





需求目标（草稿）
![草稿1](image.png)

![草稿2](image-1.png)

![右键菜单](image-2.png)

Precise and Flexible
Commit exactly what you want with line-by-line and hunk staging. Select one or more lines to split hunks into multiple changes.

Sublime Highlighting
With the power of Sublime Text syntax highlighting, you can understand exactly what's been changed in a commit. With over 40 supported languages out of the box, and automatic loading of installed third-party syntaxes, we've got you covered.

Real Git
When you're using Sublime Merge, you're using Git. View the exact Git commands you're using, and seamlessly transition between the command line and Sublime Merge.

默认折叠未更改内容


代码规范：
https://google.github.io/styleguide/rustguide.html

支持中英文



插件名：Merge
