# Nexa Mode、Computer Use 与 Chat 的 API 延迟对照

本文是第一轮基线。后续的[六条真实 API 路由、新旧版本对比和双工语音联调](API_CONTROL_REVIEW.zh-CN.md)单独报告。

本轮沿用用户选定的供应商、模型、凭据、权限和推理设置，无需新增下载、安装服务或配置代理。已有自定义连接仍由用户配置。没有自动开启屏幕共享、改变原有确认流程或切换到较小的模型。

## 设计取舍

[FlashCUA 原文](https://cmu-l3.github.io/blog/2026/flashcua/)将连续操作的间隔和一次操作的完整延迟分开计算。它的[公开实现](https://github.com/Pranjal2041/FlashCUA#how-it-works)同时控制了客户端和推理服务器。在 Nexa 中，能并行准备的历史、工具和视觉证据留在客户端处理，实际推理仍经原有 API。供应商掌控模型内核、推测解码、服务端缓存和调度。这里没有部署 GPU 服务，也没有将第三方接口当成支持差分视频的服务器。

| 入口 | 这次改变了什么 | 何时保留原路径 |
| --- | --- | --- |
| 普通 API Chat | [历史读取与请求准备](../../apps/desktop/src-tauri/src/commands/agent_chat.rs)并行。两者均完成后再应用本轮配置，取消会中止交接 | 外部运行时和已识别的本机模型维持串行准备。独立短答仍可跳过历史 |
| 共用 Agent | 用户正文和助手工具调用的[计量](../../crates/core/src/agent/context_metrics.rs)只做一次。压缩检查、前缀诊断可复用预检已完成的计量。内部启动计时可与下一个事件合并写入 | 模型、端点、消息版本或工具声明不匹配时重新分析。保留正式压缩决策、供应商实际占用校准、先持久化再发布及首段正文立即提交。不附加后台收费摘要 |
| API 连接 | [交互式推理](../../crates/core/src/llm/transport.rs)复用暖连接，后台子任务与隔离定时任务的模型步骤按需使用独立连接池。新端点初始化不占用整个供应商连接表的锁 | 只覆盖走共用 HTTP 适配器的模型步骤。独立评审、部分预检和供应商服务端限流并不受客户端连接池隔离控制 |
| Windows Nexa Mode | [时间回执](../../crates/core/src/agent/turn_loop/desktop_progress/readback.rs)区分输入送达、开始取景、帧龄和工具总耗时。过早且无变化的同窗回读先唤醒采样器，点击和搜索各按距送达 320、640 毫秒的总预算复查 | 未确认投递、目标变化、改口或接管时不能用旧计时驱动动作。超时仍需核验，不能因静止而重放点击或回车 |
| 搜索加载 | [提交后检查](../../crates/core/src/tools/nexa_desktop/page_search.rs)优先利用已有等待窗口。当同一文档的原搜索框确实从可用变为禁用时，可等至恢复或约 1 秒 | 不能确认控件身份、窗口、位置、输入代次或隐私条件时放弃延长等待。状态探测不读取搜索词，不代替目的地核验 |
| 普通浏览器操作 | [短引用](../../crates/core/src/agent/observed_controls.rs)仅用于满足条件的当前具名控件。模型可以用较短的目标描述，执行前重新绑定完整目标并走原审批。快速节奏下缩短部分指针动画，已匹配的同页表单可提前回读 | 多目标歧义、上下文不足、控件表反而变长、工具不兼容时保留完整路径。失效短码不能当原生编号使用。慢速演示、导航、桥接中断或状态不明时保持相应的保护 |

### 增量传图的边界

同一轮连续收到两张可核实来源的宿主画面时，[视觉历史处理](../../crates/core/src/agent/turn_loop/screen_delta.rs)在后台比较解码后的像素。**始终完整保留最新图。** 历史图只保留有变化的旧区域和说明。编号条与正文相距较远时，用一张 PNG 分区容纳两处差异。模型只能用最新全图定位。两张图像素完全相同时可使用原回执。

最多同时处理两组。仅接纳相同尺寸、足够小的差异区域和足够大的字节节省。用户上传、混合批次、来源不明、跨页面、裁剪标志、预算压力、改口和版本变化都可能让候选失效。请求准备完毕时还没有算完，直接使用原图。原始消息不会改写。单张图不会引用其他轮次的服务端文件。当前没有跨轮服务器像素缓存。

在 DeepSeek 上试发合成请求时，直接使用 gzip 和 Zstandard 压缩请求体都返回 400。正式接口仍用各供应商支持的原生内容格式。独立对照使用 [6 对合成网格](../../eval/interactive-2026-12-30/visual-projection.jsonl)，请求体中位数从 448,552 降至 299,848 字节，供应商报告的输入从 859 降至 709 token。两组均答对 5/6，均漏掉同一个末格。请求到结束的中位数为 752 和 790.5 毫秒。单独测缩小后的载荷未验证加速，因此实际控制循环不会等待增量计算。这个对照不代表生产路径上的命中率。

## 2026 年 12 月 30 日实测

### 分段对照

| 项目 | 原行为 | 候选行为 | 判分及限制 |
| --- | ---: | ---: | --- |
| [Windows 延迟回读模拟](../../eval/interactive-2026-12-30/readback.json) | 6/16 | 12/16 | Chromium 实际表单和选项卡事件，页面时钟与 Windows 采样信号为模拟。另两次静态对照均未误报。18 例各投递一次 |
| [浏览器单击](../../eval/interactive-2026-12-30/browser-click.json) P50 / P90 | 257.5 / 265 ms | 150 / 162 ms | 30 对，交错先后。每次都在预定控件产生一次可信状态变化，30 对均更早。只包括观察、指针呈现、命中准备与浏览器单击 |
| 浏览器短引用单击 / 输入 | 225 / 246 B | 79 / 100 B | 六个具名控件，观察正文从 1,189 降到 1,082 B，工具定义保持 3,081 B。UTF-8 JSON 字节，不代表模型的 token 数 |
| [短对话消息计量](../../eval/interactive-2026-12-30/local-counting.csv) P50 | 0.584 ms | 0.292 ms | 768 个估算 token，30 对，实际节省不到半毫秒 |
| 同一计量，长历史 P50 | 79.11 ms | 38.16 ms | 111,360 个估算 token，30 对。已预热分词器，提取项目的计量函数，使用简化消息容器。另有 192 种组合对比值全部一致 |

回读实验的 16 个有限延迟场景包含 8 个点击、8 个提交。原来已准备好的 6 个均未增加等待。其他场景中增加 180 至 360 ms，4 个仍过早返回。单独测试页面立即变为加载骨架、800 ms 后才显示结果的情形，同一禁用输入框恢复时能看到结果。信号未知或被同外观控件替换时，仍在 240 ms 返回。后者三例都只提交一次。真实 Windows UI Automation 对不同浏览器和网站的命中率仍需在相应环境单独统计。

### 真实 API 和隔离动作

使用同一个 DeepSeek Flash 官方 API，合成的中英文问题、表格、六控件页面和两色画板。Windows 测试构建运行真实 AgentExecutor、提示组装、工具调度、模型请求和流处理。独立内存数据库，只有测试工具能接收动作。没有上传个人屏幕或操作用户窗口。测试工具的画板按命中坐标判分，浏览器按控件身份判分。点击一次正确目标、零多余投递和整轮无错误完成分别统计。仅在两边均通过的同任务配对上比较耗时，P90 用最近秩。

基线取修改前的工作区快照，保留其中已有的未提交改动，两份构建共用同一测试器。首次试跑时合成画面缺少宿主要求的画面绑定，已补上相同的测试帧再开始配对。每组构建交错先后，轮换冷启动任务。计时从执行器开始，排除 UI、启动前桌面命令准备、语音和人工审批，包含模型服务和测试工具。普通问答按精确答案判定，只覆盖这些题的正确性。工具试验检查目标状态与出错情况，未对自然语言报告做独立人工盲评。

[第一轮](../../eval/interactive-2026-12-30/discovery.jsonl)每版 16 次。浏览器操作有提议因缺少或错误的观察编号被拒。后续将短引用放进模型通常复制的 ref，保留 fullRef 和冲突检查。单独重试中曾出现目标已点中但 Agent 报错。

[重复试验](../../eval/interactive-2026-12-30/repeat.jsonl)每版 36 次，问答、表格提取和 Nexa Mode 各 12 次，两版均通过。短答 P50 从 568 增至 587.5 ms，表格提取从 1,498.5 降至 1,276.5 ms。控制栏从 1,847.5 增至 1,859 ms，P90 从 2,412 降至 2,199 ms。网络和生成长度都有波动，不能由单次更快推断所有问题都会加速。

[第三轮](../../eval/interactive-2026-12-30/alias-validation.jsonl)每版 32 次，包含四类各 8 次。短答和表格提取的正确率各为 8/8，控制栏 8/8 正确点击且顺利结束。此轮短答总耗时 P50 从 638.5 增至 801 ms，表格提取从 1,497.5 降至 1,393 ms。控制栏首个正确动作从 1,028 降至 979.5 ms，结束从 1,624 增至 1,694.5 ms。

下表合并三轮中评分与输入保持一致的任务，仅描述开发过程中的样本。每项为两种题目重复 12 次，候选代码在迭代，样本不是独立随机抽取的 24 个不同任务。每格为 P50 / P90，单位为毫秒。配对差先按同一任务计算新版减旧版，再取中位数。

| 指标 | 基线 | 候选 | 配对差 | 更快的配对 |
| --- | ---: | ---: | ---: | ---: |
| 短答首段正文事件 | 604 / 1,423 | 601 / 1,603 | +36 | 10/24 |
| 短答结束 | 621.5 / 1,436 | 614.5 / 1,604 | +31 | 10/24 |
| 表格提取首段正文事件 | 1,477.5 / 2,033 | 1,307.5 / 1,891 | −113 | 16/24 |
| 表格提取结束 | 1,498.5 / 2,057 | 1,364.5 / 1,922 | −122 | 16/24 |
| 控制栏首个命中 | 1,227 / 1,757 | 1,126.5 / 1,379 | −57 | 14/24 |
| 控制栏结束 | 1,801.5 / 2,362 | 1,753.5 / 2,062 | −47 | 14/24 |

**普通浏览器单独重测。** 早期测试器给出了选中状态，但没有返回原生浏览器要求的图片和内容哈希。在第三轮，新旧版各 8 次均正确点击一次。旧评分给出 4/8 与 3/8，但被计为成功的 7 次都用满了 5 轮预算，无法证明已核验。该组的浏览器完成率和完成时长不用于判断优化。修正后的测试器使用[离线浏览器渲染](../../testdata/computer-use/latency-buttons.png)，根据实际点击更新图像，随每张图返回对应哈希、采集时间和选中控件。它要求点击后另有观察，耗尽预算、空回复和不完整执行均计为失败。正式运行时的视觉核验规则保持不变。

### 普通浏览器补齐截图后的最终结果

[最终 8 对测试](../../eval/interactive-2026-12-30/browser-api.jsonl)使用同一图片、同一测试工具、同一个评分标准，英文和中文各重复 4 次。没有计入前面的无图浏览器试验。

| 指标 | 基线 | 候选 |
| --- | ---: | ---: |
| 只投递一次并命中正确控件 | 7/8 | 8/8 |
| 点错 / 重复投递 | 0 / 0 | 0 / 0 |
| 点击后取得独立观察 | 7/8 | 7/8 |
| 全流程无错误且正常结束 | 3/8 | 6/8 |
| 首个正确动作 P50，双方均命中的 7 对 | 3,462 ms | 2,769 ms |
| 结束 P50，双方均完整通过的 2 对 | 5,418.5 ms | 4,606.5 ms |

对未命中的基线保留缺测，不能把它的耗时当成零。新版有一次曾发生工具错误但最终拿到了独立观察，另一次在获得独立观察之前耗尽 5 轮预算。两次都按失败计。两边完整通过的配对太少，现阶段只能报告这组样本，无法确认一般浏览器任务的总耗时降幅。

## 如何诊断

在获准的 Nexa 兼容只读连接上执行[统计查询](../../scripts/interactive-latency.sql)。它取最近 100 次有结束时间的运行，只输出统计类别、匿名组号、状态、耗时和事件次数。组号只在本次结果中可比较，使用配置的路由，不能据此认定实际回退端点。未观察到工具也不保证是普通问答。缺测保留空值。

* `launch_to_request_ms` 和 `launch_to_decoded_ms` 从宿主启动起算。首个解码事件有可能只是元数据。历史、上下文、工具准备可能重叠，MCP 时间已经计入工具注册。
* `frontend_first_visible_ms` 可由思考或工具卡片触发。普通 API Chat 的 `frontend_first_answer_paint_ms` 要求本轮正文已挂载、非空且处于可见区域。前端从开始流式会话计时，与后端起点不同。极短回复在渲染回调前已注销时可能缺测。
* `first_control_receipt_ms` 包括成功观察。`first_input_receipt_ms` 只计明确信号，`first_verified_effect_ms` 只计宿主给出明确核验的效果。两者都是回执到达时间。输入送达不代表任务完成。

## 验证范围

* Windows x64、MSVC、核心启用 host-tools 和 developer-eval，桌面测试关闭默认可选功能。针对性测试通过 820 项核心、72 项桌面、81 项 Playwright 和 14 项 Python 测试。TypeScript 检查通过。未运行所有平台的完整发布构建。
* 核心测试覆盖 OpenAI 兼容协议、Anthropic、Google、Vertex、Bedrock、回退与流解析等。只有 DeepSeek Flash 做了真实联网对照。其他路由通过了本地协议与运行时测试，没有据此估算各家线上速度。
* 本轮没有在用户电脑实际点击第三方应用，也没有对自由写作、长链推理和任意网站给出等效性保证。短答时延和视觉压缩的端到端收益均不稳定。验收时应检查错误样本、取消、首次操作、最终状态和费用，不能只筛选最快的成功记录。

## 复跑

普通回归不调用外部模型。Windows 原生测试可先用仓库已有的 `scripts/test-control-windows.ps1 -EnvironmentOnly` 配置当前进程。

```powershell
python -m unittest scripts/test_interactive_latency.py scripts/test_measure_nexa_mode.py
node apps/desktop/scripts/replay-desktop-readback.mjs
cargo test --locked -p nexa-core --no-default-features --features host-tools,developer-eval --lib -- screen_delta:: standard_chat_ fast_desktop_input_clock fast_continuous_recheck page_search_busy_wait launch_metrics_share interactive_transport_is context_metrics:: observed_controls::
cargo test --locked -p nexa-desktop --no-default-features --bin nexa-desktop -- agent_stream_bridge:: turn_preparation_overlaps turn_history_keeps browser::state::settle
Push-Location apps/desktop
try {
  $env:NEXA_BROWSER_BENCHMARK = '1'
  node ./node_modules/@playwright/test/cli.js test e2e/browser-agent-interaction-runtime.spec.ts e2e/chat-new-conversation-stream.spec.ts --workers=1
} finally { Pop-Location }
```

真实 API 对照需要新旧两个可信的核心测试程序，基线包含同一份[隔离测试](../../crates/core/src/agent/tests/latency_api.rs)、模块声明和测试图片。通过环境变量 `DEEPSEEK_API_KEY` 使用官方 API。比较脚本仅在显式指定 `--run-api` 时调用，按供应商定价计费。脚本拒绝覆盖原始记录。仅读取报告时无需密钥。也请勿无条件运行所有标记为 ignored 的测试。

```powershell
python scripts/compare-interactive-latency.py eval/interactive-2026-12-30/repeat.jsonl
python scripts/compare-interactive-latency.py eval/interactive-2026-12-30/browser-api.jsonl
# $before 和 $after 分别指向两份已编译的 nexa-core 测试程序
python scripts/compare-interactive-latency.py run.jsonl --run-api --before $before --after $after --pairs 4
```
