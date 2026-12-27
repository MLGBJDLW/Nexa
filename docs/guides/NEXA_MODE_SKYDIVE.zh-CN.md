# Nexa Mode 跨窗口操作与 Skydive 演示对照

[使用指南](NEXA_MODE.zh-CN.md) · [对话回归](NEXA_MODE_DIALOGUE.md) · 2026 年 12 月 25 日

当前版本采用 Nexa 自有的听音栏和主题样式。最新的跨应用、标签页、语音和视觉定位验证见[本轮验收](NEXA_MODE_VERIFICATION.zh-CN.md)。

## Windows 版 Skydive 用什么操作电脑

**两份原版安装包分析和用户报告表明，Windows 版至少有一条鼠标输入路径使用了 `SendInput`。**现有资料不足以判定某次打开应用究竟经过开始菜单、快捷键、窗口激活还是程序启动接口，也不足以判定 Windows 版是否常规读取 UI Automation（UIA）控件树。任务栏闪现、指针静止或窗口前置都不足以区分这些路径。[Windows 包检查](https://github.com/polymathicneo/Skyfall/blob/1997d615543ff092257c6817c01dd88aa9389107/ARCHITECTURE.md#L3-L22) · [计算器对照实验](https://github.com/openai/codex/issues/70243) · [鼠标调用栈报告](https://github.com/openai/codex/issues/70973)

截至 2026 年 12 月 27 日，本节按 OpenAI 的产品名 **Skydive** 检索，也检索了 SkyDive、SkyDrive 等写法。范围包括官方文档、中英文技术文章、GitHub 源码和原始故障记录。下文标出样本版本、观察方法和证据边界。此次只读公开资料，未检查本机的商业客户端、连接私有服务或独立复现报告中的故障。公开检索无法保证覆盖未索引、已删除或只在封闭社区发布的资料。

### 官方披露的交互边界

* [发布说明](https://openai.com/index/meet-skydive/)于 12 月 18 日补充 Windows 版。执行动作时仍可向模型传送桌面视频，语音直接以音频词元流进入模型。这里的全双工指用户仍能说话、模型仍能看画面、客户端仍能执行或接受修正。它不要求助手同时朗读回复，也没有给出 Windows 的固定采集帧率或模型实际消费帧率。
* [帮助中心](https://help.openai.com/en/articles/20001745-using-skydive-on-mac-and-windows)区分了告诉用户“在哪里”和受托实际点击，说明只看用户此刻能看到的内容。点击速度与模型速度可以分别调整。[系统卡第 10.1、10.4 节](https://deploymentsafety.openai.com/gpt-6-1-terra/skydive)说明使用 GPT-6.1 Terra，第一层快速检查会把可疑内容或动作交给第二层推理，允许在执行前干预。这些说明没有公开第三方应用的专用操作接口。
* **改口、手动接管、停止分开处理。** [ChatGPT Learn 的 Windows 说明](https://learn.chatgpt.com/docs/features/skydive)列出默认唤起键 Ctrl+Shift+Space。执行中可继续说或打字修正，移动鼠标或在其他应用打字可暂时接管，停手后助手可能恢复。要结束当前任务，可点 Stop，或在 Skydive 文本框外一秒内按两次 Esc。帮助中心把双 Esc 的说明放在 Mac 段落，Learn 另有明确的 Windows 条件。Nexa 的实际按键和时限以[本项目指南](NEXA_MODE.zh-CN.md)为准。

### Windows 原版客户端的证据

| 来源与方法 | 实际记录 | 对结论的限制 |
| --- | --- | --- |
| [FrankieBot 的西语静态分析](https://github.com/FrankieBot/AirPilot-Windows-10-11/blob/7c685443a5058f66af0545ed40ffa9b91b10e248/docs/Skydive-Analisis.md#L3-L32)，Windows x64 包 `26.1215.4371.0` | 作者检查了 PE 导入导出表、资源、字符串和桌面宿主。列出独立的 `Skydive.exe`、Swift 与 WinUI 组件、`SkydiveRTC.dll`、宿主和控制栏通信，以及坐标、滚动、键盘、前台变更、按下和松开未确认、绘制层排除等诊断线索 | 作者明确没有执行目标程序。控制栏与宿主之间的本机通信不能说明外部应用如何被操作。库或错误文本也不能确定某一步执行了哪个分支 |
| [polymathicneo 的英文清单与进程检查](https://github.com/polymathicneo/Skyfall/blob/1997d615543ff092257c6817c01dd88aa9389107/ARCHITECTURE.md#L3-L22)，Windows x64 包 `26.1218.6710.0` | 另一版本也看到了 ChatGPT 和 Skydive 进程、RTC 库、Swift 与 WinUI 组件，以及波形、停止提示和光标相关 XAML。清单声明了麦克风、图形捕获和 `uiAccess` 等能力 | 清单只能说明声明过能力。报告后半的测试运行在作者的 Skyfall 上，不能算作原版测试 |
| [录屏授权 #69440](https://github.com/openai/codex/issues/69440) 与 [UIAccess 启动错误 #69338](https://github.com/openai/codex/issues/69338) | 前者报告进程已有 `TokenUIAccess = 1`，仍卡在录屏确认，程序含 GraphicsCaptureAccess 相关引用。后者在设置前就出现 UIAccess 错误 | [UIAccess 涉及进程与权限边界](https://learn.microsoft.com/en-us/windows/win32/winauto/uiauto-securityoverview)。[UIA 控件模式](https://learn.microsoft.com/en-us/windows/win32/winauto/uiauto-controlpatternsoverview)才描述按钮调用、滚动等语义。两份记录均不能证明遍历控件、调用 Invoke 或接受了录屏授权 |
| [计算器 #70243](https://github.com/openai/codex/issues/70243) 与 [内核转储 #70973](https://github.com/openai/codex/issues/70973) | 一位用户两次对照发现，后台游戏运行时计算器点 8 报 SendInput 插入 0 个事件，而按键 8 和截图仍可用。另一位在 `26.1218.6710.0` 报告同一 Skydive 线程有嵌套的 `NtUserSendInput` 栈段及低级鼠标钩子回调 | 这是 Windows 鼠标输入路径的直接线索。外层栈由报告者重建，重入导致死锁是其解释。触发条件和其他输入路径未获官方确认 |
| [显示器切换的 ETW 跟踪](https://github.com/openai/codex/issues/69354#issuecomment-7864667165)、[同一作者的复测](https://github.com/openai/codex/issues/69354#issuecomment-7997143215)与[另一台单显卡机器 #70112](https://github.com/openai/codex/issues/70112) | 一台机器换屏后记录到 Skydive 进程的 DXGI 不支持错误，后续版本在改变显示配置后未再出现相同提示，但未跑完整任务。另一台只观察到等待超时 | 同样的连接失败提示可能伴随不同事件。[DXGI 获取帧文档](https://learn.microsoft.com/en-us/windows/win32/api/dxgi1_2/nf-dxgi1_2-idxgioutputduplication-acquirenextframe)说明等待期间没有新帧也会超时。不能断定所有失败都与显卡有关，或只使用一种采集 API |
| [连接初期 #69350](https://github.com/openai/codex/issues/69350) 与 [已建立媒体连接的文字任务 #70402](https://github.com/openai/codex/issues/70402) | 前者收到 STUN 应答后就断开，后者报告 ICE、DTLS 协商完成，看到数据通道活动，但捕获到的 89 个视频包都只有填充，界面仍在等待 | 后者明确漏抓了部分包，也无法判断数据通道是否另传静态图。连通、首张可用图、服务端响应、动作派发要分别计时，不能从一次失败推导正常帧率或消息格式 |
| [输入与接管 #69305](https://github.com/openai/codex/issues/69305)、[疑似误暂停 #69324](https://github.com/openai/codex/issues/69324)、[停止后重开失败 #69482](https://github.com/openai/codex/issues/69482) | 用户分别报告投递未确认且偶发右键菜单、无人主动操作时被要求停鼠标、点停止后指针恢复但旧进程仍在 | 这些是复测用例。无法据此确定内部去抖阈值，或保证停止后进程已经退出 |
| [浮层样式 #69516](https://github.com/openai/codex/issues/69516)、[微软拼音候选遮挡 #69449](https://github.com/openai/codex/issues/69449)与[跨屏标注 #69315](https://github.com/openai/codex/issues/69315) | 报告者测到一个置顶且带 NOACTIVATE 的 WinUI 宿主窗口。另有控制条换行挡住输入法候选、多屏标注返回主屏时崩溃的记录 | 需分别验收可见区域、鼠标穿透、键盘焦点、中文输入法和换屏。一个窗口的样式不代表全部浮层 |

### macOS 公开逆向能补充什么

多份报告检查了相同或相邻版本。相同字段被多次发现，能提高对字段存在的把握，仍然无法替代 Windows 调用跟踪。

* [Valen Team 中文原文](https://valen-team.github.io/zh-Hans/blogs/open-skydive-duplex/)的[原始索引](https://valen-team.github.io/zh-Hans/blogs/open-skydive-duplex/research-evidence.json)注明样本是 macOS ARM64 `26.1213.1002518`，没有运行会话或测量服务端。音频、视频、动作更新各有状态。动作队列条目同时记录观察、指令修订和停止条件，因而能表达两种独立失效情形。按钮移位时坐标过期，用户说“只圈出来”时即使按钮原地不动，旧点击也已过期。
* [ClementineY 的两版 Swift 类型对照](https://github.com/ClementineY/inside-skydive/blob/901ad54aff1953bc4c314eccd126003457d1c4b2/README.md#L3-L24)在 `1002518`、`1002552` 都追到帧遥测、动作更新、执行队列和回复进度。采集时间在遥测中必填，在动作更新中可缺省，不能据此声称每条命令都绑定唯一帧。[输入与恢复分析](https://github.com/ClementineY/inside-skydive/blob/901ad54aff1953bc4c314eccd126003457d1c4b2/research/03-execution-and-review/01-command-dispatch-and-recovery.md#L34-L90)还区分了控制栏输入与桌面输入、按住的键和按钮、打断及新画面要求。
* [ramitbuilds 的报告](https://github.com/ramitbuilds/OpenSkydive/blob/1be394819f53693a6f982275ba86314ddcdc4bcd/docs/REVERSE_ENGINEERING.md#L28-L45)是在 Windows 上离线分析 **Mac 安装包**。[模块表](https://github.com/ramitbuilds/OpenSkydive/blob/1be394819f53693a6f982275ba86314ddcdc4bcd/docs/REVERSE_ENGINEERING.md#L118-L124)、[philipclark 的独立报告](https://github.com/philipclark/freefall/blob/1801a8a42d38b13322cd34540abdaf48d80ba4a5/docs/REVERSE_ENGINEERING_DOSSIER.md#L100-L134)和 [aezizhu 的样本记录](https://github.com/aezizhu/skydive-reverse-engineering/blob/d870b52e50976a9e073eae93f80d83fefcc98086/README.md#L1-L27)给出屏幕采集、辅助功能、指针输入、绘制和焦点管理线索。Mac 的 AX 相关能力无法证明默认上传整棵树，也不能推出 Windows 一定调用 UIA。
* [aninstein 的较新 Mac 样本](https://github.com/aninstein/openskydive/blob/a65ad808e335c25f39f8d62ebb4866340a5d673f/docs/references/skydive/original.md#L3-L64)追踪了 `26.1217.1002610` 的取帧调度、切屏等待、指令版本比较和静音恢复时的音频时间检查。主动请求新观察与视频编码器生成关键帧是两个概念。[chutewire 的静态证据对照](https://github.com/krazyjakee/chutewire/blob/5004745c90a57fdf7d57dca29c901b936ef23cef/docs/skydive.md#L45-L54)还区分了开始、增量、就绪、取消和本地模拟。只看到一段增量不能当作完整操作已获准执行。

### 开源实现与实测的适用范围

这些项目提供可读源码或可复查的测试方法。它们的选择、时间和限制只属于各自的实现。

| 问题 | 一手实现或实验 | 可借鉴的做法 |
| --- | --- | --- |
| 能否在后台无感操作任意控件 | [Mars-CRM-Agent 在 Windows 11 上的对照实验](https://github.com/Mars-CRM-Agent/OpenSkydive/blob/dac57c2c23b6e66ac24be075059be0a57a4368f5/docs/windows-input-spike.md#L1-L40)在自建或自行打开的测试窗口中比较 Win32、计算器、记事本、资源管理器和 Electron。所测 UIA 读取没有切前台，部分控件模式调用成功却改变了焦点，窗口消息的效果因应用而异。另见[控件读取](https://github.com/Mars-CRM-Agent/OpenSkydive/blob/dac57c2c23b6e66ac24be075059be0a57a4368f5/native-win/src/win/uia.rs#L55-L118)和[真实输入路径](https://github.com/Mars-CRM-Agent/OpenSkydive/blob/dac57c2c23b6e66ac24be075059be0a57a4368f5/native-win/src/input/send.rs#L20-L58) | 分别验证控件可读、动作可用、目标获得焦点、用户焦点是否保留。不能承诺通用的后台点击 |
| 视觉和控件树如何配合 | 微软 UFO 的[混合定位说明](https://github.com/microsoft/UFO/blob/eae3c0a8d168c47cb10df0652e293e092eda1078/documents/docs/ufo2/core_features/control_detection/hybrid_detection.md#L1-L34)及[合并代码](https://github.com/microsoft/UFO/blob/eae3c0a8d168c47cb10df0652e293e092eda1078/ufo/automator/ui_control/screenshot.py#L1223-L1275)保留 UIA 候选，用视觉检测补充自绘区域，按边界重叠去重 | 同一位置的标签、父行和按钮可能重叠。去重只减少候选，最终仍要检查窗口、遮挡、实际语义和可操作性 |
| 边说边做能否提前首击 | [Valen 的合成语音回放](https://valen-team.github.io/zh-Hans/blogs/open-skydive-duplex/)以最后有声包为零点，长句示例中本地识别加 DeepSeek Vision 的首击为 −1848 毫秒，等待正式转写的 Gemini Live 路径为 +791 毫秒。[回放说明](https://github.com/Valen-Team/open-skydive/blob/c5a4c35ff475cd6fea41da5fc1286d2b33d654bc/docs/performance.md#L265-L286)和[增量处理](https://github.com/Valen-Team/open-skydive/blob/c5a4c35ff475cd6fea41da5fc1286d2b33d654bc/desktop/incremental.mjs#L106-L150)还说明了改口与预览 | 两个数字各取一次脚本确认的回放，不能用来比较模型平均速度。可先准备定位，待指令明确再执行。把“点搜索，改成帮助”作为测试，旧目标应收到零次点击 |
| 打断打字后如何恢复 | Valen 的 [Windows 输入实现](https://github.com/Valen-Team/open-skydive/blob/c5a4c35ff475cd6fea41da5fc1286d2b33d654bc/desktop/windows.mjs#L340-L374)检查焦点、发送数量和部分失败后的释放。[可选的输入核对](https://github.com/Valen-Team/open-skydive/blob/c5a4c35ff475cd6fea41da5fc1286d2b33d654bc/docs/windows-input-verifier.md#L5-L17)只覆盖特定单次输入，不适用于实时会话和敏感草稿 | 已完整写入就不重打。仅在同一输入框、已写入精确前缀、光标在末尾、用户确认后才补余下文字。其余情况保持暂停，不重放点击和提交 |
| 跨平台动作如何落地 | MiniSkydive 分别使用 [Windows 虚拟桌面坐标与输入](https://github.com/MiG-NJU/MiniSkydive/blob/ea8252910bd03098c0fe0563aabea74e0f2f65fd/src/skydive_agent/actions/windows_executor.py#L1038-L1124)和 [Android 手势回调与节点输入](https://github.com/MiG-NJU/MiniSkydive/blob/ea8252910bd03098c0fe0563aabea74e0f2f65fd/android/app/src/main/java/ai/miniskydive/app/service/MiniSkydiveAccessibilityService.kt#L212-L254) | 共用意图、动作编号和结果格式，坐标映射与执行器按平台实现。手势完成后仍要检查业务结果 |
| 如何辨认第三方观察工具 | [SkydiveSpeechWindows 的窗口筛选](https://github.com/xuc225404-cell/SkydiveSpeechWindows/blob/edc39a4174763dff5ae758bc3ed3b1890e579021/target.h#L15-L34)与[中文说明](https://github.com/xuc225404-cell/SkydiveSpeechWindows/blob/edc39a4174763dff5ae758bc3ed3b1890e579021/README.md#L65-L69)针对可见的 Skydive 回复层做 OCR。[NVDA Bridge](https://github.com/sinabahram/nvda-skydive-bridge/blob/3a43f884613a69a692d93de876cbaf1da312634a/README.md#L51-L75)则让助手向专门的前台输入框写入带序号的回复 | 读出 Skydive 界面与 Skydive 读取其他应用是相反的方向。外部工具能朗读回复，不证明原版用 OCR 识别桌面或提供语音合成接口 |

模型层还有另一条可对照的研究路线。[Skydive-Neo 论文第 3 节](https://arxiv.org/html/2612.36607v1#S3)把音频、截图和动作交错建模。它适合研究句中停顿、改口和连续观察，无法用来解释闭源模型的内部结构。下文的 [Freefall 对照](#freefall-能解释哪些现象)另列出规划提示与 Windows 实际可执行范围的区别。

### 对 Nexa 的工程建议与验收

下列项目用于设计和复测，不代表所有建议均已实现。要验证“后台 API 打开了应用”，先区分几种机制。读取焦点只是在观察。[Invoke](https://learn.microsoft.com/en-us/windows/win32/api/uiautomationclient/nf-uiautomationclient-iuiautomationinvokepattern-invoke)可直接请求控件执行动作，[ShellExecuteW](https://learn.microsoft.com/en-us/windows/win32/api/shellapi/nf-shellapi-shellexecutew)可向系统请求打开对象，[Nexa 的开始菜单流程](../../crates/core/src/agent/turn_loop/start_menu.rs)则通过用户能看见的界面选择。几种操作可能产生相同画面。建议逐步记录执行方式、窗口和动作编号，分别核对实际接收者和最终效果。

1. **看见目标。** 在已授权画面内把图像像素映射回对应显示器，保留原点、缩放、采集时刻和窗口身份。[Windows 捕获范围](https://learn.microsoft.com/en-us/windows/apps/develop/media-authoring-processing/screen-capture)可以是窗口或显示器，[绝对鼠标坐标](https://learn.microsoft.com/en-us/windows/win32/api/winuser/ns-winuser-mouseinput)还要区分主屏与整个虚拟桌面。验证左侧负坐标副屏、不同缩放和切屏后首帧。自有浮层可请求[排除出捕获](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwindowdisplayaffinity)，仍需实测遮挡与遮罩。
2. **确定接收者。** 对不明确的可见目标，参考[本机控件探测](../../crates/core/src/tools/computer_use_tool/windows/probe.rs)和 [ElementFromPointBuildCache](https://learn.microsoft.com/en-us/windows/win32/api/uiautomationclient/nf-uiautomationclient-iuiautomation-elementfrompointbuildcache)核对位置。查询放在[独立的 COM 工作线程](https://learn.microsoft.com/en-us/windows/win32/winauto/uiauto-threading)。[激活窗口可能被系统拒绝](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setforegroundwindow)，[切换中读取焦点可能暂时无效](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getguithreadinfo)。打字前用[本机输入状态](../../crates/core/src/tools/computer_use_tool/windows/input_state.rs)核对前台及实际编辑区，不能只比进程名。
3. **分清投递与效果。** [SendInput](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-sendinput)返回插入输入流的事件数，且受 UIPI 限制，返回值和错误码无法单独确认是否被 UIPI 拦截。核对请求数、已插入数和新画面中的目标变化。出现错误菜单、焦点转移、只写入半句或连接断开时，将结果记为待核实，先读回原目标再决定下一步。
4. **让停止独立生效。** [微软的低级鼠标钩子建议](https://learn.microsoft.com/en-us/windows/win32/winmsg/lowlevelmouseproc)要求尽快返回，把工作移交其他线程。停止不应等待模型、截图、UIA 或网络。拦住新输入，撤销未派发动作，释放本任务持有的按键和鼠标按钮，丢弃迟到的旧回复。开始新任务或恢复时重查授权、接收窗口、用户最新要求及新帧。不要把停止解释成撤销已经发生的外部效果。

**Android 的对应检查。** 本项目的[取景](../../apps/mobile/src-tauri/gen/android/app/src/main/java/com/nexa/mobile/PhoneScreenCapture.kt)调用无障碍截图接口，[手机控制服务](../../apps/mobile/src-tauri/gen/android/app/src/main/java/com/nexa/mobile/PhoneAccessibilityService.kt)处理节点动作、手势回调和中断。以下是 Android 平台的适配依据，未据此推定存在官方 Skydive 安卓客户端。

* [节点刷新和屏幕边界](https://developer.android.com/reference/android/view/accessibility/AccessibilityNodeInfo)可用于确认原节点是否仍在视图树。滚动、旋转、换应用后重查窗口、节点和坐标。参考 [Appium 的失效元素处理](https://github.com/appium/appium-uiautomator2-server/blob/56bf27a222b9aa242e6a40cf87825b78b443b7be/app/src/main/java/io/appium/uiautomator2/model/ElementsCache.java#L69-L129)，匹配不唯一或新元素身份不同就中止复用。
* [派发新手势](https://developer.android.com/reference/android/accessibilityservice/AccessibilityService#dispatchGesture(android.accessibilityservice.GestureDescription,android.accessibilityservice.AccessibilityService.GestureResultCallback,android.os.Handler))会取消正在进行的手势，包括用户的手势。用户接管时停止排队，分别处理[完成和取消回调](https://developer.android.com/reference/android/accessibilityservice/AccessibilityService.GestureResultCallback)，再核对新画面。遇到[安全窗口限制](https://developer.android.com/reference/android/view/WindowManager.LayoutParams#FLAG_SECURE)应交还用户。
* 若另行使用 [MediaProjection](https://developer.android.com/media/grow/media-projection)连续采集，每次会话须取得同意。尺寸改变时重建坐标映射，收到 `onStop` 后释放资源并让待执行动作失效。若经 Google Play 分发，还须核对[无障碍 API 政策](https://support.google.com/googleplay/android-developer/answer/10964491?hl=en)。通用助手不能仅凭语音交互自称合资格的无障碍工具。政策限制用该接口自主发起、规划和执行决策，另行规定了确定性脚本和经验证无障碍工具的适用范围。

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
