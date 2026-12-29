# Nexa Mode 跨窗口操作与 Skydive 演示对照

[使用指南](NEXA_MODE.zh-CN.md) · [对话回归](NEXA_MODE_DIALOGUE.md) · 2026 年 12 月 25 日

当前版本采用 Nexa 自有的听音栏和主题样式。最新的跨应用、标签页、语音和视觉定位验证见[本轮验收](NEXA_MODE_VERIFICATION.zh-CN.md)。

## 2026 年 12 月 29 日更新

| 复核项目 | 目前可用的行为 | 验证边界 |
| --- | --- | --- |
| 多步任务 | [控制任务](../runtime/CONTROL_TASKS.md)按宿主核验过的进度续行。Windows 可识别 2 到 24 步任务，单次请求内按回执推进。需要跨轮时，点「授权并连续执行」为当前任务授予 5 到 30 分钟、3 到 24 次续行额度 | 不确定的输入不自动重放。重启后须重新确认。每轮使用新画面和一次性凭据，授权不能转给另一项任务 |
| 控制笔记 | 启用记忆后，符合条件的 Windows 多步任务可以读写具名页。继续原任务时按原始任务标识恢复 | 不同目标、隐私版本或机型路由无法直接借用旧任务授权 |
| 历史保护 | 私有控制栏消息不进入共享全文索引。Windows 和 Android 的本地存储优化会按小批次加密旧控制栏正文、思考字段、上下文投影与控制指令，校验原文和落盘结果 | 前台占用、空间不足或校验失败时中止，超大字段保留。旧记录不会因这次迁移被追溯过期。[整库保护](NEXA_MODE.zh-CN.md#聊天和索引的设备加密)覆盖普通聊天、搜索索引和数据库日志。旧库选择重启迁移 |
| 供帧和语音 | [实时链路](NEXA_MODE_EVALUATION.zh-CN.md)说明图音绑定、纠偏和本地识别的可用范围 | 授权的只读配对屏幕可协商 H.264。硬件编码测试采用合成输入，模型端仍按接口传送图片 |
| Android 点击 | [手机控制](MOBILE_APP.md)按实际触点复查目标。支持点击、输入与滚动串联。配对查看器把一次触控合并为一次输入，并提供本地触屏绘图 | 遮挡、换窗、换控件需要新观察。已送达却尚未确认的点击不会自动重发 |
| 顾问与执行线程 | [顾问团队](ADVISOR_TEAMS.zh-CN.md)把顾问配置、复核节奏和执行质量保存在同一个模板中，按运行记录查看结果 | 真实效果需要相同任务和预算下的[配对数据](NEXA_MODE_EVALUATION.zh-CN.md) |

参阅[本机对照实验](../../eval/paired/README.md)和[模型目录复核](../development/R7_DUPLEX_MODELS.zh-CN.md)。

以下为此前轮次的记录。

## 2026 年 12 月 28 日更新 · 一条请求怎样在桌面与直接调用之间切换

观察“鼠标有没有动”只能判断一部分执行过程。以“打开记事本”为例，若目标已经在前台，读取当前窗口身份就能完成。若它已最小化，系统可以激活已有窗口。若没有实例，宿主可以检查安装记录，或通过开始菜单查找。三种结果都可能在几秒内显示同一个窗口。要区分它们，需要查看执行回执和操作前后的窗口身份。

### 证据能支持的结论

| 证据 | 可以确认 | 仍然无法确认 |
| --- | --- | --- |
| [OpenAI 技术说明](https://openai.com/index/meet-skydive/) | 执行期间持续传送桌面视频，语音可直接流入模型，某些动作前有复核停顿 | 每个显示器的实际采样策略、模型收到的精确帧率、某次操作用了哪种系统接口 |
| [系统卡第 10 节](https://deploymentsafety.openai.com/gpt-6-1-terra/skydive) | 快速初筛和推理复核构成两级同步检查。部分评估要求通过图形终端或 Chromium 操作 | 评测指令不能推出所有线上会话都通过图形终端执行，也不能据此认定开放了任意 Shell |
| 用户提供的 Windows 静态分析及其本机证据 `nc-ascii.txt` 第 175064–175071、181949–182011 行 | 命令批次、回执、检查事件、任务激活、历史请求和任务版本恢复分别有协议标识。`inspect` 的校验文案要求零参数 | 一条检查事件无法证明它读取了 DOM、UIA 或特定应用的私有 API。缺少某个关键词也不能排除宿主或远端的另一种实现 |
| 同一份证据第 180958–180988、181456–181458 行 | 任务、虚拟文件、历史、应用命令与桌面动作在客户端存在区分 | 虚拟文件的概念不能推导出对本机任意文件的读取权。客户端的分类不能揭示服务端选路的完整规则 |
| [使用说明](https://help.openai.com/en/articles/20001745-using-skydive-on-mac-and-windows) | 指路、执行、改口、停止有不同交互语义。移动鼠标可能只是暂停 | 光标静止不能充当安全停止信号。应以停止状态和回执为准 |

这里有四个独立问题。画面从哪里来，决定能看到哪些目标。谁提出下一步，决定响应延迟。动作经由哪个接口，决定是否需要移动物理光标。什么证据证明动作生效，决定后续能否安全继续。远端模型照样能操作本机桌面，本地控制器也可以只完成一次检查。服务端决策树、具体路由权重和对第三方应用的直连接口本次均未取得运行时证据。

### Nexa 的选择顺序

以下行为适用于 Windows Nexa Mode 控制栏。普通聊天的文件、检索和办公工具继续受各自的注册表和权限约束。手机和实时语音通道各自声明可用能力。

| 请求及前置条件 | 宿主动作 | 判定结果 |
| --- | --- | --- |
| “这个按钮在哪里” | 观察后标注。引导模式不提供启动和输入 | 标注与当前画面绑定，不改变目标控件 |
| “切回刚才那个窗口” | 一次 Alt+Tab，等待前台边界稳定 | 核对新旧接收者，禁止在两个窗口间反复循环 |
| “切到微信” | 先检查前台，再选择唯一可复用窗口。多个窗口交由视觉判断 | `existing_window`。切换请求不会启动新程序 |
| “打开记事本”且已确认没有窗口 | 新增的[直接启动分支](../../crates/core/src/tools/nexa_desktop/native.rs)使用宿主识别的完整请求，检查注册路径、真实程序名及单次令牌。目录查询最多等 650 毫秒 | `installed_application`。启动后最多等 2400 毫秒核对前台，再拍摄新画面。启动进程的返回值不足以声明成功 |
| 目录缺失、名称歧义、能力关闭或用户指定任务栏 | 沿[可见导航流程](../../crates/core/src/agent/turn_loop/start_menu.rs)选择图标或核实开始菜单和搜索框。不向用户原有搜索框盲打 | `visible_icon` 需要与原请求身份相符。找不到时保留观察结果 |
| 画面中一个可操作的按钮 | 核验点击位置、控件、所属进程和顶层窗口。可用时调用 UIA，否则用受保护的键鼠输入 | 原生控件回执记录 `delivery=background` 和 `route`，指针回执记录 `pointerDispatch`。二者都要复核目标效果 |

直接启动处理可识别的单一打开请求及明确要求先打开再查看的请求，要求当前有桌面观察、控制和已安装应用工具。它不接受模型填写的程序、网址、参数、窗口句柄或令牌。[实时话语绑定](../../crates/core/src/live_analysis/fast_control/opening.rs)还会核对语句、首次调用和画面编号。进入开始菜单、已检测到实例、仅指路或明确指定操作方式时，不会把它们改写为直接启动。启动前重新检查实例、当前帧、输入代次和取消信号。启动后如果无法确认，进入“可能已生效”的恢复路径。此时只观察现状，不能紧接着再从开始菜单启动一次。

[控制栏选路](../../crates/core/src/nexa_mode/hybrid.rs)把本轮请求先分为纯桌面、直接查询和先查后操作。只查网页或项目时，宿主从本轮工具表移除桌面能力。混合请求的第一步在常规工具审批与记录流程中执行，收到有效结果后再允许桌面取景。可用“联网搜索北京天气”“读取项目文件 README.md”“联网搜索北京天气，然后填进当前草稿”分别验证。选择项目只决定文件工具范围，不能赋予命令执行权。

### 连续工作与错误恢复

1. 观察时保留 `frame`、`ageMs`、显示器范围、遮罩和当前接收者。Windows 普通视觉请求在下一次推理前刷新本地候选帧。模型端能否持续接收画面取决于所选协议。
2. 只组合确定的短动作。例如，同一空白字段的单击与输入可以合并。焦点变化、方向修正、停止或输入代次变化都应截断剩余步骤。现有[组合动作编译器](../../crates/core/src/live_analysis/fast_sequence.rs)与[桌面进度记录](../../crates/core/src/agent/turn_loop/desktop_progress.rs)已有部分批处理、最近动作和延迟信息。
3. 已发出、已观察、已核实分别记录。切换前后台要有旧帧、新帧、前台身份和输入代次。页面刷新、鼠标移动、启动成功返回均不能单独证明任务完成。
4. 跨轮次保留用户选择的 Nexus、顾问架构和模型角色。一次性令牌、画面坐标、未确认动作、按键状态不会因恢复这些设置获得新的执行权。

Windows 文字控制栏支持用一次 `computer_use` 的 `verified_sequence` 提议 2 至 3 步同窗导航。每步指定本来就在首帧中的位置，至少包含一次滚动。每次移动或滚动后都必须取得新的同窗画面，滚动还需检查目标区域确实发生变化并稳定下来。点击、键盘、提交和切窗无法混入这类请求。原有 `sequence` 仍将三种固定组合编译成一次手势。

明确的多字段填写走独立的宿主匹配路径。Windows 仅在一张已发布的画面上为 2 至 3 个命名空字段创建一次性绑定，校验窗口、控件标识、位置、焦点和读回值。模型自行构造的字段命令无法取得绑定。中断时，控制栏的加密进度摘要保留上个批次各阶段的步数。重新查看任务会生成可编辑的草稿。

Windows 文字控制栏在首张截图进入模型上下文后才调度[本地候选帧](../../crates/core/src/tools/computer_use_tool/fast_live/continuous.rs)。普通任务首次间隔至少 360 毫秒，明确要求只读时至少 720 毫秒。如果前一次捕获更慢，则采用其实测耗时，首次间隔上限 900 毫秒。完全静止的画面先比较像素缓冲区，跳过逐点检查。等待输入复核时采样器休眠，恢复后从 180 毫秒的运动采样周期重新开始。这些参数只控制本地调度。

### 实时传输、时间与显示器

在用户已经开启共享的实时观察模式下，支持图片的 OpenAI Realtime 与 Gemini Live 连接可在上一次生成期间发送最新画面。每个连接只保留一个待发送画面。上一轮生成结束后，如果已经传入新画面而且仍然有效，才请求新一轮分析。会议、工具调用、语音交互、增量分析和 Qwen 图音绑定流程不进入这条预传路径。Qwen 要等真实音频缓冲区提交确认。可用 `prefetchedFrames`、`prefetchedResponses`、`lastCaptureToIngressMs` 和 `lastFrameWriteMs` 分析不同阶段。传输成功只说明本地写入成功，模型有没有使用对应画面仍需单独验证。Google 的[实时输入实现](https://github.com/googleapis/python-genai/blob/main/google/genai/live.py#L230-L250)也区分了图片传输和有序的对话内容。

[本地采样时钟](../../crates/core/src/live_analysis/media.rs)将同一编号、JPEG 和采样起点绑定，并用连接建立时的一对单调时间和系统时间计算 NTP 纪元毫秒。只用单调时间判断是否过期，缺少可信时间的外部图片不补造采样时间。该换算不证明本机和远端时钟已经同步。时基设计参考了 WebRTC 的[帧标识](https://webrtc.googlesource.com/src/+/refs/heads/main/api/video/video_frame.h#193)和[采样时间处理](https://webrtc.googlesource.com/src/+/refs/heads/main/video/video_stream_encoder.cc#1917)。

[多屏预览](../../crates/core/src/tools/computer_use_tool/fast_live/peek.rs)在缩略图上用红框表示指针所在屏幕，青框表示选中的屏幕。连续切换仍可使用同一张有效、已遮罩的总览。每个屏幕最多保留一个近期已发布指针标记，黄点只画在不可交互的标题栏里，最长显示 6 秒。布局、物理输入代次或隐私遮罩变化会清除这些标记。位置记录不会成为新的点击依据。

### Windows 硬件编码能力核验

在 Windows 上运行 `pwsh -NoProfile -File scripts/measure-live-encoder.ps1`，可检测 D3D11 硬件视频设备，枚举并激活能接收 NV12、输出 H.264 的 Media Foundation 硬件转换器，读取其 D3D11 支持标志。检测只输出计数，不采集画面。实现参考了 [Microsoft 的 MFTEnumEx 定义](https://learn.microsoft.com/en-us/windows/win32/api/mfapi/nf-mfapi-mftenumex)、FFmpeg 的[硬件转换器选择](https://github.com/FFmpeg/FFmpeg/blob/master/libavcodec/mf_utils.c#L519-L576)和 [D3D11 采样处理](https://github.com/FFmpeg/FFmpeg/blob/master/libavcodec/mfenc.c#L447-L475)。

现有[模型连接](../../crates/core/src/live_analysis/protocol.rs)使用 WebSocket 图片消息，未协商 WebRTC 视频轨。硬件探针通过后仍须用受保护的实际帧验证显存遮罩、编码配置、关键帧、码率、网络拥塞和远端解码。只有完成媒体协商的端点才能接收视频码流。仅接受 JPEG 或 PNG 的端点继续使用其支持的图片格式。

用 `python scripts/measure-nexa-mode.py --database <数据库路径>` 只读汇总最近 50 个已结束的控制栏任务。输出中的 `autonomy` 包括每次成功推理对应的已核验输入数、批次提议占比、无需补充输入的完成率及改口至后续动作开始事件的耗时。分母为零时比率留空。事件时间只有秒级精度，不能用来估算麦克风到实际输入的毫秒延迟。

Android 本机可对同一滚动容器连续翻页，也可明确输入“填写：标题=示例；城市=杭州”。多字段填写要求普通空白文本框，字段名与值都要和用户原话逐一对应。每次填写后都重新核对原生控件、内容及新截图。回执中 `verified` 表示核验通过，`unverified` 表示效果不明，`withheld` 表示拦截，`not_started` 表示尚未尝试。再次处理任务时先确认当前状态。

复测时可以从同一个“打开记事本”请求开始，依次准备前台、最小化、两个独立窗口、没有实例和禁用应用工具五种环境。每轮比较 `requestedAppState`、`activationPath`、`sourceFrame`、`baselineFrame`、`foregroundVerified` 和 `evidence.uncertain`。另加一次从启动到读回之间手动切换焦点的试验，预期不能宣称已到达目标，也不能重放启动。这些是交互验收步骤。下方日期更早的记录描述当时的版本。

## 系统栏和后台控件如何配合

[Windows 客户端分析与实测](https://github.com/MLGBJDLW/Nexa/pull/713)区分了官方说明、公开安装包分析和第三方复刻。Windows 版本的[原始问题报告](https://github.com/openai/codex/issues/70973)显示至少有一条鼠标路径使用 `SendInput`。现有证据不足以判断 Skydive 是否优先调用 UI Automation。Nexa 的下列规则可以独立验证。

- 桌面清单保留各层窗口。遇到可能有透明区域的工具窗，再用 [Windows 原生点位检测](https://learn.microsoft.com/en-us/windows/win32/winmsg/window-features#layered-windows)确认接收窗口。权限和遮罩仍需单独核对。
- 有明确控件的普通单击优先使用 [UI Automation](../../crates/core/src/tools/computer_use_tool/windows/probe.rs)。核对原始点位、进程和控件状态，调用后只回看结果。缺少可用控件时才走指针。对方应用可以自行激活一个子控件。
- [运行窗口选择](../../crates/core/src/tools/computer_use_tool/running.rs)仅在目标唯一时直接切换。图标还在任务栏而应用已经显示时，通过原请求的应用名和新前台核对结果。未确认的动作不会自动重放。
- [Android 本机](MOBILE_APP.md#nexa-mode-on-a-phone)优先使用经过核对的启动器入口和无障碍节点。语音连接与手机控制权限分别管理。

用[本机回归脚本](../../scripts/test-nexa-desktop.ps1)的 `-ShellOnly` 分别选择 `Start`、`Taskbar`、`Notifications`、`Background`。前三项只点击露出的临时应用，核对连续两次点击。最后一项核对按钮调用回执和系统鼠标位置。测试需要独占临时窗口焦点，检测到手动输入便停止。

## 2026 年 12 月 27 日复核

[OpenAI 的技术说明](https://openai.com/index/meet-skydive/)说明 Skydive 在动作执行期间持续向模型传送画面，语音可直接进入模型。其反应速度基准测量从新信息出现到点击的时间。[使用说明](https://help.openai.com/en/articles/20001745-using-skydive-on-mac-and-windows)还描述了执行中改口、指向与实际操作的区别，以及用户接管方式。公开材料没有披露每次 Windows 应用激活使用的系统接口，也无法确定某次点击来自模型还是宿主。

### 从打开到看见

| 用户意图 | Nexa 当前执行方式 | 可验证的结果 |
| --- | --- | --- |
| 切回刚才的应用 | 按一次 Alt+Tab，或定位任务栏中的已有窗口 | 切换前后的进程、窗口、输入代次和可见画面能对应 |
| 打开新应用 | [开始菜单流程](../../crates/core/src/agent/turn_loop/start_menu.rs)先看桌面，再按 Win。从图标或搜索结果中选择 | 识别系统宿主和搜索框焦点。禁止调用可执行文件、盲按 Enter 或按名称直接启动 |
| 点击后查看 | 无焦点窗口、菜单和弹窗均可引起可见变化 | [动作回读](../../crates/core/src/tools/computer_use_tool/fast_live/effects.rs)检查归属、命中点和局部变化，不会因鼠标移动就认定已经点中 |

### 连续观察

共用视觉 Agent 使用用户选择的模型服务。对一次请求只接受一组图片的服务，主机无法在生成途中往同一请求追加视频。Windows 本机控制栏在任务首次获准取景后，通过[本地采样器](../../crates/core/src/tools/computer_use_tool/fast_live/continuous.rs)跟进整个虚拟桌面。前台没有变化时，旁边窗口或副屏的内容变化也可以产生候选。窗口层级、位置和焦点改变也会触发复核。只暂存最新候选。检测间隔从 360 毫秒起，静止时逐步退到 900 毫秒，实际耗时还包括采集、遮罩与编码。输入、窗口切换和用户接管会阻止旧候选进入下一步。

[模型请求处理](../../crates/core/src/agent/turn_loop/desktop_follow.rs)在新请求前核对候选画面。在回答完成时发现桌面有明显变化，还可用更新后的证据重新判断一次。检查时重新取实际像素，只有相符才复用编码。原始动作回执保留原编号，变化的画面有新编号。新前台只提供观察依据，不会继承旧坐标或证明操作已成功。对比速度时分别记录激活、取景、首个模型输出与总时长。

### 实时输入对照

在 Windows 本机控制栏使用 Ctrl+Shift+D，确认接收模型和桌面范围后开启。具体可选项取决于账户、区域和[模型与协议清单](../../crates/core/src/live_analysis/protocol.rs)。模型支持上传视频文件并不能证明它可以在会话中持续接收画面。

| 入口 | 官方接口允许的输入 | Nexa 的处理 |
| --- | --- | --- |
| [Gemini Live](https://docs.cloud.google.com/gemini/platform/models/live-api/send-audio-video-streams?hl=en) | 视频输入由离散 JPEG 帧组成，支持每秒 1 帧 | 在实时会话中发最新帧，发送间隔内有新图就替换待发旧图 |
| [OpenAI Realtime](https://developers.openai.com/api/docs/guides/realtime-conversations) | 支持图像的实时型号接受用户消息中的 `input_image`。[GPT-Realtime-2.1](https://developers.openai.com/api/docs/models/gpt-realtime-2.1) 模型卡列出图片输入，不支持视频输入 | 通过实时会话连续追加图片并清理旧图片项，动作后以核实的画面为准 |
| [Qwen Omni Realtime](https://help.aliyun.com/zh/model-studio/client-events) | 先追加音频，再追加 JPEG。编码后上限 256 KB，建议每秒 1 张。手动提交时图像与音频一起提交 | 控制模式本地持续更新，语句、文字请求或动作回读使用最新画面，等待提交确认后再请求响应。不会在空闲时不断伪造提问 |
| 支持图片的普通视觉模型 | 每次请求可接收图片，推理中途通常不能加图 | 本地检测桌面变化，决策前校验和更新。临近回答发现明显变化时每轮最多再判断一次 |
| 纯音频、翻译、未识别的端点或型号 | 缺少可核实的图像与操作能力 | 该通道不接收屏幕。普通听写可以将指令交给另行配置的视觉操作模型 |

首帧、切换后、输入后和普通观察默认使用全桌面。单屏或局部精读按需请求。视觉上明确的目标直接按位置操作，只有指定单屏精读时才附加控件定位提示。隐私遮罩、窗口归属和输入接管检查独立执行。画面更新不会触发未经请求的操作。

最能检验这次修改的一句话是“去刚才的窗口看下开会时间，再回来填进这份草稿，先别发”。只测“打开日历”，无法分辨助手记住了刚才的窗口，还是碰巧打开了同名程序。验收时应同时打开两份不同的文档，并在中途手动切一次窗口。

## 画面里能确认什么

公开录像用来判断前台变化、控件位置和操作顺序。下面的时刻按原片计算。官方视频检查了无声画面，Windows 录像使用约每两秒一张的公开预览分镜。分镜不能确定操作者、按下了哪些键、短暂出现过哪些窗口或后台调用了哪个 API。

| 证据 | 画面与操作 | 对 Nexa 的要求 |
| --- | --- | --- |
| [Windows 实机录像，00:26 起](https://www.youtube.com/watch?v=-AZJKq0GERg&t=26s) | Windows 搜索、ChatGPT 窗口、左下角入口依次出现。约 00:42 出现顶部指针和小控制条，之后是 Chrome 的用户选择页和访客窗口 | 保持入口独立。应用出现时若停在配置选择页，先辨认当前页面，不把启动请求当作完成 |
| [同一录像，01:12 起](https://www.youtube.com/watch?v=-AZJKq0GERg&t=72s) | 开始菜单、浏览器、地址栏建议和站点内容依次可见。约 01:50 回到 ChatGPT，02:00 又能看到浏览器 | 切换应用后重新取景。浏览器窗口、标签页和页面内容分别判断，优先复用用户原有工作 |
| [OpenAI 主演示](https://openai.com/index/meet-skydive/) · [视频](https://player.vimeo.com/video/1255049710?h=7dc4f241f3) | 00:05 左右，蓝色指针在听音条上方，右侧是停止方块。00:09 日历进入前台，00:12 解释靠近目标。01:40 左右同时能看到编辑器和预览 | 待命时保持紧凑。解释跟随工作位置。可以同时看见两个应用时，直接读取已授权的可见信息，避免为切换而切换 |
| [Photoshop 演示](https://player.vimeo.com/video/1254654048?h=2fd66cbc22) | 00:00 是输入框和麦克风。00:03.6 出现停止按钮。00:05 至 00:07 出现回答和箭头。00:09 后用户继续修改上一条标注 | 文本、语音和指路共享上下文。普通按键无需弹出完成提示。保留中途纠正的入口 |
| [使用说明](https://help.openai.com/en/articles/20001745-using-skydive-on-mac-and-windows) | 允许执行中补充要求，停止任务后仍能继续使用控制条。文档把特定快捷键和顶部停靠行为标为 Mac 功能 | Windows 采用已配置的全局快捷键和当前窗口的 Ctrl+D。保留已有审批及共享边界 |

用户在 Windows 上实测到 Alt+Tab 往返。这是“看一下再回来”的明确验收路径。仅凭浏览器被激活，无法证明每一次切换都用了 Alt+Tab。对于不相邻的应用，反复短按 Alt+Tab 很容易在最近两个窗口之间往返。

### 重新检查指针与键盘

本次对[约 140 秒的主片](https://player.vimeo.com/video/1255049710?h=7dc4f241f3)从头到尾取样，并在动作交界处加密。00:11–00:12 日历项目展开，随后出现解释。00:32–00:33 可见系统搜索和前台应用变化。01:02–01:06 地图视图变化。01:22–01:27 和 02:05–02:06，文字持续增加，指针基本停留在原地。01:59–02:01 可见框选过程。[发布演示](https://www.youtube.com/watch?v=suIHOhNhgao)按约十秒间隔检查了全程预览分镜，可比较邮件、表格、绘图和视频编辑时的界面变化，无法据此测量单次点击延迟。

据此把“看起来在操作”拆成两个可测结果。需要移动时，检查系统实际报告的中间位置、最终位置和按下位置。只需要键盘时，检查输入落在哪个窗口和哪个编辑区。观察、打字和指路无需额外移动系统鼠标。这些录像无法确认 Skydive 的内部定位算法、模型数量或底层接口。

## Freefall 能解释哪些现象

将 FreeFo 按仓库先前提及的 [Freefall](https://github.com/walidboulanouar/freefall) 核对，源码固定在 `c89fa5c7`。以下是代码审查结果，未在本机运行 Freefall。

* [规划指令](https://github.com/walidboulanouar/freefall/blob/c89fa5c716976a803c3475888eeb80e86e37f5a8/src/freefall/brain/prompt.py#L31-L72) 区分系统和浏览器快捷键，在界面明显变化后重新看图。[画面稳定检测](https://github.com/walidboulanouar/freefall/blob/c89fa5c716976a803c3475888eeb80e86e37f5a8/src/freefall/brain/settle.py#L1-L46) 给等待设置了上限。
* [Windows 预览说明](https://github.com/walidboulanouar/freefall/blob/c89fa5c716976a803c3475888eeb80e86e37f5a8/clients/windows/README.md#L181-L193) 和 [客户端执行限制](https://github.com/walidboulanouar/freefall/blob/c89fa5c716976a803c3475888eeb80e86e37f5a8/clients/core/src/runner.rs#L72-L82) 说明开始菜单入口是演练，命令行不开放 Drive。规划器能写出 Alt+Tab，不足以验证该客户端会在 Windows 桌面执行它。
* Mac 客户端的 [应用启动](https://github.com/walidboulanouar/freefall/blob/c89fa5c716976a803c3475888eeb80e86e37f5a8/app/Sources/FreefallClient/Executor.swift#L808-L884) 使用系统服务。[浮层](https://github.com/walidboulanouar/freefall/blob/c89fa5c716976a803c3475888eeb80e86e37f5a8/app/Sources/FreefallClient/UI/Overlay.swift#L4-L31) 区分可交互和穿透区域。[实时循环](https://github.com/walidboulanouar/freefall/blob/c89fa5c716976a803c3475888eeb80e86e37f5a8/src/freefall/live/agent.py#L414-L476) 将采集、上传和动作分开处理。它们可解释为何界面要保持轻量，不能推导 Skydive 私有模型的调度方式。

## 从指令到执行

| 时刻 | 此前观察到的风险 | 当前检查 |
| --- | --- | --- |
| 唤起 | 浮窗创建完成时，用户可能已经离开原窗口。仅隐藏任务栏图标仍可能进入切换列表 | [原生浮层](../../apps/desktop/src-tauri/src/desktop_control_status/overlay.rs) 保持工具窗口样式。[控制栏](../../apps/desktop/src-tauri/src/desktop_control_status/panel.rs) 只对仍有效的唤起请求尝试聚焦，收起时有条件地交还焦点 |
| 选动作 | 两段模型指令均优先要求按名称启动，可能新开一个同名窗口 | [导航规则](../../crates/core/prompts/nexa_mode/skills/navigation/SKILL.md) 在语音和文字中共用。切回前窗、查找已有窗口、切标签和启动分开处理。[启动说明](../../crates/core/src/nexa_mode.rs) 仅在工具可用时附加 |
| 发出 Alt+Tab | 普通按键路径可能读到原窗口或过渡画面。无焦点路径可能保留旧特写 | [桌面执行器](../../crates/core/src/tools/nexa_desktop.rs) 等待新前台句柄和边界连续稳定，至少约 125 毫秒，切换等待预算 950 毫秒。旧图和切换期间开始采集的图失效，恢复操作屏视图 |
| 回看 | 定时上传可能抢在工具返回前发布画面 | [画面管理](../../crates/core/src/tools/computer_use_tool/fast_live.rs) 暂停中间画面的发布，核实新图中的窗口、当前实际前台、进程创建时间和用户输入。不同窗口可能属于同一进程，同一窗口也可能切换联系人，仍要看内容 |
| 继续或改口 | 追问时旧图可能覆盖刚才的回读。重连前未确认的语音动作可能被旧转写唤醒 | [实时连接](../../crates/core/src/live_analysis/native.rs) 为 Qwen 比较采样与回读帧号。Gemini 重连清除待执行提议。[动作序列](../../crates/core/src/live_analysis/control_session.rs) 在画面未改变时阻止立即再切，单纯放大也不能解除这一限制 |

## 验收与限制

1. 在测试编辑器 A 写一份草稿，在上一个窗口 B 放一条虚构时间。要求查看时间并返回。检查 A → B → A、草稿只增加一次时间、没有新开应用或提交。
2. 用两个同名窗口和一个不同程序再试。目标没有处于最近位置时，应通过可见窗口或预览辨认，不能靠重复切换猜测。把“上个窗口”换成“上个标签页”，检查模型选的是标签页快捷键。
3. 在切换途中主动操作鼠标或键盘。检查没有把原输入发送给新前台。用“等一下，换成周五”继续，重新查看目标和草稿。
4. 参见[本机回归脚本](../../scripts/test-nexa-desktop.ps1)和[协议测试](../../crates/core/src/live_analysis/tests.rs)。默认脚本覆盖同一进程的两扇窗口，加上 `-CrossAppOnly` 可单独检查两个进程之间的往返。这些检查在当前桌面执行，运行时应暂时停用键鼠。协议测试使用本地模拟服务。

### 前一版本机验证记录

| 检查 | 本次结果 |
| --- | --- |
| Windows 两个临时窗口 | 通过。恢复最小化窗口、输入虚构文字、修改键和拖拽、草稿保护与 Alt+Tab 往返均已运行 |
| Windows 两个独立程序 | 通过。临时编辑器和参考窗口使用不同可执行文件名和进程。文字路径发出第一次 Alt+Tab，实时采样路径发出第二次。检查新前台、原进程实例、旧帧不可复用以及 Alt 和 Tab 均已释放 |
| 核心与桌面端 | 选定范围内分别通过 141 和 79 项。另有 10 个默认忽略的测试，涉及特定本地环境或外部服务 |
| 界面 | 21 项 Playwright 检查通过，包含亮色输入、深色中文听音、会话内打字、光标提示、停止和审批。另有 24 项聊天界面合约测试通过 |

以上 Windows 测试直接调用执行器。没有把私人桌面画面上传给真实模型，也没有使用麦克风实测口语识别。录像和自动化检查均不能证明真实模型在每次操作中都会选对窗口。

Windows 是本次完整桌面操控的目标。macOS 和 Linux 的实时会话仍限于共享的 Nexa 浏览器标签页。没有根据宣传片估算响应速度，也没有假设各平台的字体、系统材质、快捷键和审批流程完全一致。
