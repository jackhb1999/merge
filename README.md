# 插件名：Merge

# 需求目标（草稿）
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

支持中英文


# 代码规范：
https://google.github.io/styleguide/rustguide.html

# 实现说明

## 对照需求

| 需求 | 实现 |
| --- | --- |
| 独立侧边栏 | `plugin.toml` 声明 `[[contributes.views]] id = "merge"`，`on-view:merge` 激活，`Views::render` 返回主题化 `Body::Html` |
| 1. 三角向下展开、不跳 tab | 每行左侧 `data-act="expand"` 只切换 `State::expanded`，diff 通过 `post_view_message` 增量插入当前行下方；`active_tab` 不变。点击文件名才切到对应 tab |
| 2. 工作区 M / 暂存区 S | `Section::badge()` 给行和 tab 统一前缀 `M` / `S`，暂存后同一文件在暂存区显示 `S` |
| 3. commit 后清空输入框 | `commit` 成功后 `State::message.clear()` 并刷新 |
| 4. ⑂ 切换分支、pull / push | `⑂ <branch> ▾` 展开本地分支列表（`git for-each-ref`），选择后 `git switch`；右侧两组按钮执行 `git pull` / `git push` |
| 5. 不显示 `diff --git` | diff 只渲染 hunk 内容，不显示 `diff --git` / `index` / `---` / `+++` / `@@` 头；hunk 条只有两个行号 |
| 6. 优化界面闪烁 | 视图文档是**常量**：`ui::shell()` 只返回一份不含任何状态、文件名、分支名的 HTML，插件与页面都无法让它变化，因此 frame 永不重建。分支菜单、分组三角、行选中、上下文折叠、自动换行、tab 切换全部在页面内处理；插件侧通过 `post_view_message` 增量下发 `state` / `tab` / `inline` / `inline-all`；页面加载后回送 `ready`，插件按 0 / 250 / 1000 ms 重试补发初始状态；仅 git 状态计数真正变化时才 `refresh_view`，此时文档不变故不会闪烁 |
| 7. 更贴切的侧边栏标识 | `icon.svg`：两条分支汇合为一个提交的图形，插件与视图均使用它 |
| 文件 tab 只展示文件内容 | `active_file` 存在时只渲染该文件的行 + 全部 hunk（含折叠未更改块），不渲染 Summary、Working Directory、Staged Files 列表；tab 栏仍保留 |
| 分组三角 = 展开/收起本区所有 diff | `toggle-all` 一次把该区所有文件加入/移出 `expanded`，批量下发 `inline-all` 增量消息；文件列表始终可见 |
| 整文件删除显示红色 D | `Entry::deleted()` → `badge_for` 返回 `D` + `badge-d`（`--openidea-danger`），行与 tab 一致 |
| 暂存/提交/拉取/推送等展示命令 | `Git::commands` 记录每一次 `git` 调用，`record_commands` 不再过滤任何命令；首屏记录读取命令，之后动作命令追加且不会被刷新冲掉，日志上限 16 条 |
| Precise and Flexible | 每个 hunk 提供 Stage Hunk / Discard Hunk / Unstage Hunk；选中一行或多行后 Stage Selected Lines 用 `git apply --cached` 拆分暂存（`build_partial_patch` 与 `git add -p` 同样的变换） |
| Sublime Highlighting | `highlight.rs` 基于扩展名的轻量词法着色（关键字、字符串、注释、数字、函数、类型），覆盖常见语言；非完整 Sublime 语法引擎 |
| Real Git | 所有操作走 `git` 进程，视图底部显示最近执行的精确命令文本 |
| 补丁保真（EOF / CRLF） | `parse_patch` 保留每行原始字节：CRLF 的 `CR` 属于内容并原样保留；`\ No newline at end of file` 变成所跟随行的 `no_newline` 标记。`build_partial_patch` 按 git 的写法重新输出该标记并在必要时把「无换行的删除」拆成「删除 + 新增」，因此暂存结果与工作区字节完全一致，不会多加一个换行 |
| hunk 内的 `+++` / `---` | 文件头只在第一个 `@@` 之前识别；进入 hunk 后 `+++counter;`、`---` 一律按内容处理（增行 / 删行），不会被误判成文件头而丢失 |
| 默认折叠未更改内容 | 连续超过 3 行的上下文折叠为「⋯ N unchanged lines」，点击展开 |
| 支持中英文 | `host::locale()` 选择 `i18n::strings`；清单标题由 `locales/zh-CN.json` 翻译 |
| 右键菜单 | Open in Editor / Copy / Select All / Hide Whitespace Changes / Word Wrap，含 Ctrl+Enter、Ctrl+C、Ctrl+A |
| 文件 tab 只显示当前文件 | `applyTab` 在切换文件时强制替换内容区，不再叠加之前点过的文件；同一文件仍走 `setRow` 原地更新 |
| 徽章颜色 | `Entry::added()` / `badge_for()` 按 D 红、A 绿、S 蓝、M 黄着色，行与 tab 一致 |
| diff 行窗口化 | 插件给最终 `chunk` 加 `last`；页面只把视口附近的行放入 DOM，视口外等高占位，滚动时交换；选中状态和 hunk 文本取自页面缓存，自动换行时暂时退化为完整渲染 |
| git 操作 loading | `Action.request` 贯穿动作与 `done` 消息；成功、失败和超时都会结束 loading；提示在内容区居中显示 Spinner 与文字，无遮罩、无卡片、`role="status"` |
| 提交/推送/拉取后刷新 | 仓库动作成功后重置 `Sent`，`commit` / `push` / `pull` 都重新下发工作区与暂存区文件列表；已提交文件从暂存区消失 |
| 精简提交区 | 移除 `cursor` 状态字段、页面节点和 `line` / `column` 文案，提交按钮旁不再显示「行 1, 列 1」 |

## 代码结构

| 文件 | 职责 |
| --- | --- |
| `src/lib.rs` | `Plugin` / `Views` 实现、视图状态、动作分发、增量消息 |
| `src/git.rs` | `Git` 命令封装、porcelain 状态解析、`Patch`/`Hunk` 解析、部分暂存补丁生成、分支/pull/push |
| `src/ui.rs` | HTML 片段渲染：折叠上下文、hunk 工具条、分支菜单、右键菜单、命令日志 |
| `src/ui/shell.rs` | 从 `web/` 内联常量 shell，保证视图文档不变 |
| `web/shell.html` / `web/styles.css` / `web/app.js` | 页面外壳与样式、增量打补丁、diff 行窗口化、loading |
| `src/protocol.rs` | 沙箱页面 `postMessage` 协议解析 |
| `src/i18n.rs` | 中英文 UI 文案 |
| `src/highlight.rs` | 轻量语法着色与 HTML 转义 |
| `locales/zh-CN.json` | 清单字符串中文翻译 |
| `icon.svg` | 侧边栏与插件图标 |

## 能力与风险

| 能力 | 风险 | 原因 |
| --- | --- | --- |
| `project.read` | 低 | 读取项目根目录、在根目录运行 git、打开编辑器位置 |
| `vcs.read` | 低 | `host::pending_commit()` 读取 IDE 正在准备的提交草稿 |
| `events` | 低 | `vcs-changed` 时刷新侧边栏 |
| `process:git` | **高** | 运行 `git status` / `diff` / `apply` / `add` / `restore` / `commit` / `switch` / `pull` / `push`。授权时 IDE 在 `PATH` 中解析 `git` 并固定可执行文件 |
| `clipboard` | 中（可选） | 右键菜单 Copy；拒绝后其它功能正常 |

`process:git` 会真实修改索引、工作树和分支，Discard Hunk / Discard All 不可由插件撤销，使用前请确认 diff。

## 构建与验证

```sh
cargo fmt
cargo test
openidea-plugin check
openidea-plugin build
openidea-plugin link
```

在 **设置 › 插件** 中允许权限后，打开右侧 **Merge** 工具窗口，或运行 **Merge: Open**。
`cargo test` 使用 SDK 的 MockHost，不需要 IDE 或真实仓库。

其中 `src/git.rs` 的一组测试会在 `target/merge-git-tests/` 下建临时仓库并调用**真实 git**，
直接比对索引里的字节，覆盖：末尾换行缺失（单侧 / 双侧）、CRLF 文件、只选中 hunk 的一部分、
以及看起来像文件头的行。运行这些测试需要本机有 `git`。




# TODO问题
* 对于一个文件下多个git工程文件的适配




# 优化
所有 git 操作都走 process:git 跑真实 git 子进程，且“每次动作成功后清空缓存、强制重新下发工作区/暂存区文件列表”。对照 OpenIDEA 的插件运行时模型，「卡」的根源基本能锁定。

一、先说为什么会卡（这是关键，决定怎么改）

OpenIDEA 的 1.x API 是纯同步的，几个硬约束直接解释了“慢”和“卡住不动”的体感：

1. 插件是单 actor 线程，调用不并发。每次 git status/diff/push 的 host 调用都会阻塞这个插件实例，直到 git 进程返回。返回前视图收不到任何新状态 → 你点一下按钮、界面就“顿”在那，直到命令跑完。
2. 每次操作都 fork 一个 git 子进程。进程 spawn（尤其 Windows）本就贵；如果一次刷新里跑了 status + for-each-ref + 每个文件一次 diff，就是 N 次 fork+exec 串行叠加。
3. 动作后全量重读。README 写“commit/push/pull 成功后清空发送缓存，强制重新下发工作区与暂存区列表”——等于每次都重跑 git status+diff，大仓库/冷 index 时特别慢。
4. 有硬性时间预算：普通命令/事件调用 5 秒墙钟上限，tasks.begin 开的任务才有 60 秒。git push/pull 走网络，一旦超过 5s，实例会被直接判超时重启——这正是“push/pull 卡住甚至失败”的原因。
5. 好消息：插件跑在自己独立线程，不是 IDE UI 线程，所以不会冻结整个 IDE，只是这个面板自己不刷新。

二、按收益排序的优化方案

① 把网络类操作（push / pull / fetch）挪到 tasks API —— 收益最大

这是当前最可能“卡死”的点。这些命令走网络，必须放到 tasks world 里跑，拿 60s 预算 + 进度上报 + 可取消，调用立即返回、后台跑完再 post_view_message 推结果：
// 现在：handle 里直接 process::run("git push") → 同步阻塞，>5s 就超时
// 改法：
let task = host::tasks_begin("Pushing…", /* cancellable */ true)?;
// 在任务预算内跑 git，周期性 report_progress / check_cancelled
host::tasks_report(&task, 0.5, "negotiating…")?;
let out = host::process_run("git", &["push"])?;   // 隔离在 60s 预算里
host::tasks_report(&task, 1.0, "done")?;
host::post_view_message("merge", &done_msg(out))?;


tasks 就是官方给“Long-running work with a progress indicator and a longer time budget”的接口，正好治这个病。

② 减 fork：能合的 git 调用合并，只读状态尽量走 host vcs API

• git status --porcelain=v1 -z --untracked-files=all 你们已经是一次调用拿全量，保持；别再按文件循环跑 status。

• diff 不要“每展开一个文件跑一次 git diff -- <path>”。改成一次 git diff（工作区）+ 一次 git diff --cached（暂存区）拿全量 patch，在 Rust 侧按路径切分缓存，render_inline 直接从缓存取。文件多时这能把 N 次 spawn 降到 1~2 次。

• 只读信息优先用 host vcs.wit（status / diff / log / blame） 而不是自己 spawn git：它是原生 Rust（ide-vcs crate），省掉进程 spawn，且可能命中宿主缓存；同时不用吃 process:git 这个高风险授权。

• 暂存区 diff 直接用 host::pending_commit()（vcs.read，API 1.3），一次调用拿到“此刻会提交什么”的逐文件 diff，替代自己跑 git diff --cached。

③ 别“动作后全量重读”，改增量失效

现在“成功后清空缓存强制全量重下发”太重。改成：

• 动作只改了已知几个路径 → 只重读这几个文件的 status/diff，增量 post_view_message 更新对应行，不重建整个文件列表；

• 靠 vcs-changed 事件（你们已经订阅了）做兜底失效，而不是每次动作都无条件全刷；

• 全量重读只在真正需要时（branch switch、pull 后）触发。

配合你们已有的“shell 恒定、文档不变、只推增量”架构，这一步能把每次点击的耗时从“秒级全量”压到“毫秒级局部”。

④ 给 diff 设上限 + 高亮别阻塞

• 超大文件 / 超大 diff：限制单文件 diff 字节数，超了只回概要 + “在编辑器打开”，避免解析几十 MB 卡住 render。

• highlight.rs 的词法着色对超长行做截断保护，别让 O(n²) 的字符串拼接拖慢。

• 你们 web 侧已做行窗口化（只渲染视口附近行），这是对的，保持。

⑤ 利用可观测性先定位，别盲调

OpenIDEA 在 Settings › Plugins 会显示 p95 调用延迟、激活次数、超时。先跑一轮，看是 git status 慢、还是 diff 慢、还是 push 慢——用数据决定先优化哪条，比猜高效得多。

三、优先级建议

优化项 收益 成本 建议

push/pull/fetch 走 tasks 高（治卡死/超时） 中 先做

diff 合并成 1~2 次 + 缓存 高（减 fork） 中 紧随

只读走 host vcs / pending_commit 中高 中 一并

动作后改增量失效 中 中 迭代

diff 大小上限 / 高亮保护 中（防病态用例） 低 顺手

用 p95 延迟先定位 — 低 第一步

四、一句现实提醒

彻底“不阻塞”要等 API 2.0 的 WASI async 组件，1.x 就这同步模型，绕不开。 所以 1.x 的正确姿势是：别让任何单次调用靠近 5s——网络操作进 tasks，纯 git 读取减 fork + 走 host vcs + 增量，卡的问题基本就能解决。

需要的话，我可以基于你 README 里 src/git.rs、src/lib.rs 的动作分发结构，把“push/pull 迁到 tasks + diff 合并缓存 + 动作后增量失效”写成一版可直接 cargo build 的改动骨架。要我继续吗？
