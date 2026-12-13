# 插件名：Merge

一个精确的 Git 提交侧栏 —— 行内差异、按行与按块暂存、分支一键切换、拉取推送，且每一步都对应真实执行的 git 命令。

# 需求目标（草稿）
![草稿1](image.png)

![草稿2](image-1.png)

![右键菜单](image-2.png)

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
| push/pull 任务化 | `run_git_action` 用 `host::begin_task` 把网络动作放进 60s 预算并支持取消；task 不引入后台线程，git 仍同步执行 |
| diff 合并与大小保护 | 工作区/暂存区各一次 `git diff` 按路径切分，沿用 fingerprint 缓存；单文件 diff 超 4 MiB 或整份超 16 MiB 时改为「在编辑器打开」，超长行截断着色 |
| git 操作 loading | `Action.request` 贯穿动作与 `done` 消息；成功、失败和超时都会结束 loading；提示在内容区居中显示 Spinner 与文字，无遮罩、无卡片、`role="status"` |
| 提交/推送/拉取后刷新 | 仓库动作成功后重置 `Sent`，`commit` / `push` / `pull` 都重新下发工作区与暂存区文件列表；已提交文件从暂存区消失 |
| 精简提交区 | 移除 `cursor` 状态字段、页面节点和 `line` / `column` 文案，提交按钮旁不再显示「行 1, 列 1」 |
| 同一文件夹下多个 git 工程 | `Project::vcs_roots()` 发现映射到项目中的多个 worktree，只取当前文件夹下的仓库；页首 `◈` 以仓库文件夹相对路径区分并完整展示（如 `team/alpha`，仓库本身为 `.`），绝对路径放在 tooltip；状态按「项目 + 仓库」隔离，所有 git 命令带 `-C <仓库>` 执行，`open-in-editor` 与 IDE 提交草稿按当前仓库换算路径；刷新时重新发现仓库 |
| 分支下拉交互 | 点击分支/仓库项后 `hideMenu()` 立即收起下拉框，点击空白处或 Esc 同样收起；切换仓库时页面清掉旧仓库的文件行 |
| AI Commit | 显式点击按钮后，用当前仓库暂存 diff、文件路径、提交框草稿和设置规则构造提示词，交给用户已登录的 Claude Code / Codex CLI；结果只写回侧边栏输入框，详见下方「能力与风险」 |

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
| `process:claude` | **高**（可选） | AI Commit 选中 Claude Code 时，运行本机 `claude` CLI 生成提交信息；拒绝后仅 AI Commit 不可用 |
| `process:codex` | **高**（可选） | AI Commit 选中 Codex 时，运行本机 `codex` CLI 生成提交信息；拒绝后仅 AI Commit 不可用 |

`process:git` 会真实修改索引、工作树和分支，Discard Hunk / Discard All 不可由插件撤销，使用前请确认 diff。

### AI Commit 的数据流 / Data flow

- **触发**：只有显式点击提交区的 **AI Commit** 按钮才会运行；打开侧边栏、刷新或普通 git 动作都不会启动 AI。
- **发送的内容**：当前仓库的暂存补丁（`git diff --cached`，按设置的 `maxDiffKb` 截断，默认 64 KiB）、暂存文件路径及 `A` / `D` / `R` / `C` / `T` / `M` 状态、提交框里已写的文字，以及设置中的语言 / 风格 / 正文规则。未暂存改动和 IDE 的 pending commit 草稿不会发送。
- **使用的程序与后端**：按设置 `backend` 调用本机 `claude`（默认）或 `codex`。Claude 使用 `-p` 打印模式，禁用工具、MCP、slash 命令和会话持久化；Codex 使用 `exec` 只读沙箱与临时会话，忽略用户配置和规则，并关闭 shell、图片、多代理与应用。模型名可选；登录状态、账号和最终模型服务由用户在该 CLI 中配置，插件不保存 API Key，CLI 可能把提示词转发给它所配置的模型服务。
- **权限被拒绝时**：AI Commit 会显示 `... is not allowed. Grant process:claude / process:codex to Merge in Settings › Plugins.` 错误；提交、diff、暂存、分支、拉取／推送等其它功能不受影响。生成结果只清理后写回 Merge 侧边栏的提交输入框，不修改 IDE 的 pending commit 草稿，也不需要 `vcs.write`。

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



# TODO


# 报错
* 

# 优化
所有 git 操作都走 process:git 跑真实 git 子进程，且“每次动作成功后清空缓存、强制重新下发工作区/暂存区文件列表”。对照 OpenIDEA 的插件运行时模型，「卡」的根源基本能锁定。

一、先说为什么会卡（这是关键，决定怎么改）

OpenIDEA 的 1.x API 是纯同步的：插件有独立线程，不冻结 IDE UI；但同一实例内调用串行排队、绝不并发。一次 git 调用会阻塞本实例，期间面板收不到新状态。普通调用 5 秒预算，任务内 60 秒；`Task::report` 与 `Task::is_cancelled` 每次调用都会续期预算。

## 已实现的优化

| 项 | 实现 |
| --- | --- |
| push/pull 进 task | `run_git_action` 用 `host::begin_task`（可取消），报告开始/完成。task 只把预算从 5s 抬到 60s 并允许取消，不会让调用立即返回：git 仍同步跑在本插件线程上，单个 git 进程硬上限约 60s。页面的 8s loading 兜底只影响提示显示，不影响动作完成通知。 |
| diff 合并 | `State::snapshot` 每次最多跑两次 `git diff`：工作区一次、暂存区一次；`patch_file_path` 按路径切分后继续走原有 fingerprint 缓存。展开 N 个文件不再产生 N 次 spawn。 |
| 大小保护 | 单文件 diff 超过 4 MiB 只返回「在编辑器打开」；整份 diff 超过 16 MiB 不解析；`highlight.rs` 对超过 4096 字符的行截断。web 侧行窗口化保持不变。 |

## 评估后的剩余项

| 项 | 结论 |
| --- | --- |
| 只读改走 host vcs API | `vcs_status` 可用；`vcs_diff` 只有「工作树 vs HEAD/revision」语义、超过 4 MiB 失败，没有 `--cached`；`pending_commit()` 是否等价于完整 cached patch 需实测，不能假定。因此暂存区 diff 暂保留 `git diff --cached`，写操作也没有 host 等价 API，仍走 `process:git`。 |
| 动作后增量失效 | `push_inlines` 的 fingerprint 已挡掉未变化 diff 的重发，`push_content` 也按 group 比较；动作后重读的真实成本是 1~2 次 git 调用，收益中等，不是数量级变化。先完成上面的减 fork，再按 p95 数据决定是否继续。 |
| p95 观测 | Settings › Plugins 的延迟/超时面板零成本，先定位瓶颈再继续改。 |
| 真正异步 | 1.x 做不到；要「调用立即返回、后台跑完再推消息」需等 API 2.0 的 WASI async。 |


