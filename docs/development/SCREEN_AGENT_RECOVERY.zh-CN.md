# Nexa Mode 从当前界面接手任务

2026 年 12 月 29 日 · [操作说明](../guides/NEXA_MODE.zh-CN.md) · [控制任务架构](../runtime/CONTROL_TASKS.md) · [协作与委派](ORCHESTRATION_STUDY.zh-CN.md)

## 为什么会在第一步后停下

一次请求中，用户说的是想要的结果。点击、获得焦点、填好字、提交、进入新文档和读出结论是不同的事件。只看一张最终截图，或者只检查模型是否发出了结束信号，都会遗漏中间断点。

代码复核和离线复现发现了几条独立的路径。

* 查找已有标签或软件面板时，短语可能被判成普通启动指令。模型只观察一次就结束时，原控制器未必会检查目标是否出现。
* 旧的可见性检查会在整张图上有遮罩时跳过定位。新路径仅在能确认前台窗口和可见像素时继续。无法核实的区域仍然不可用。运行时若只记录“零候选”，就很难分辨是没有匹配、被跳过、超时，还是提示在压缩上下文时被移除了。
* 点击搜索框后，焦点切换可能让输入操作中断。一次只点击了输入框、确定没有写字的回执，和一次不能确定是否发出按键的回执，需要不同的处理。
* 组合检索中，首次点击之后可能再次取景。只接受最早帧作为最后一个按键的比较基准，会丢掉真实的中间帧。另一方面，搜索框获得焦点、建议下拉、广告展开或页面动画都无法单独证明用户要去的页面已经打开。

从一次回执只能知道当时可核实的事实。上面列的是可独立复现的机制，不能据此断言某个用户的所有中断都来自同一个原因。

## 对现有系统的取舍

| 一手资料 | 可以借鉴的做法 | Nexa 的设计判断 |
| --- | --- | --- |
| [Microsoft UI Automation 树](https://learn.microsoft.com/en-us/windows/desktop/winauto/uiauto-treeoverview)和[查找元素](https://learn.microsoft.com/en-us/windows/win32/winauto/uiauto-obtainingelements) | 控件视图能提供按钮、菜单和可操作内容的结构。查找范围可以限定到有关的窗口或控件。 | 从已授权的可见前台窗口取证。先判断归属、角色和可见区域，再按请求决定是否需要名称。不要从桌面根遍历所有窗口。 |
| [UFO²](https://arxiv.org/abs/2504.14603) | 中央协调器维护任务，应用层处理具体交互。视觉和 UIA 可互相补充。 | 保留一个持有输入权的控制器。把定位、读取、输入和验收拆开。不同应用共用进度检查，只有确实需要特殊核验时才进入专门的适配器。 |
| [Microsoft Hybrid Computer Use](https://github.com/microsoft/Hybrid-Computer-Use/blob/main/README.md) | 可访问性接口和基于像素的交互可供按需选择。 | 同步使用已有控制权限和画面，按同一帧合并线索。文字位置不能自行成为可点击的原生控件。 |
| [UI-TARS](https://arxiv.org/abs/2501.12326) | 论文将识别里程碑、反思错误和多步推理纳入 GUI 任务。 | 不假设换一个提示词就能获得训练带来的效果。由运行时记住已确认的进度，出现提前结束时提供具体反馈并限制重复次数。 |
| [OSWorld](https://arxiv.org/abs/2404.07972) | 按受控初始状态与执行后的实际结果评估计算机任务。 | 用真实控件的选中状态、实际表单提交次数、是否进入新文档验收。截图命中率与模型决策成功率分开报告。 |

## 控制器的职责

1. **解释目标。** 用户已经在工作途中时，先检查当前状态。精确的单步快捷键复用已有处理器。识别不出的口语指令，在模型通过正常权限取得画面后，也能接受[结果复核](../../crates/core/src/nexa_mode/screen_goal/follow_through.rs)。这条路径不能主动扩大取景权限。
2. **寻找候选。** [定位器](../../crates/core/src/tools/computer_use_tool/fast_live/locator.rs)在当前窗口内结合控件角色、名称、同义词和画面文字。页面里的同名按钮不能取代应用页签。部分扫描不声明唯一。只有匹配类别、来源、位置、置信信息和必要的状态进入定向提示。原始标签和编辑器值不进入定位提示。
3. **执行一步，再核对效果。** [导航状态](../../crates/core/src/nexa_mode/screen_goal/navigation.rs)区分聚焦、文字输入、已提交、加载、已进入和结果。控制器会根据新的证据改选下一步。未命中时可以放大、等加载或尝试另一入口。看不清并不表示目标不存在。
4. **处理提前结束。** 模型若只说“我去查”“页面上没东西”，[执行循环](../../crates/core/src/agent/turn_loop.rs)在剩余预算和授权内重新判断。观察不会刷新操作预算。无法确认是否已经送达的输入不能自动重发。用户接管、停止、验证码、缺少权限或确实需要区分账号时交回控制。
5. **带着澄清继续。** 两个同样可信的页签让控制器无法选择时，可以问左右位置。后续回答只关联同一会话、模型、设备、隐私范围内最近一次要求区分页签的任务。重新取景，重新找两个同时可见的页签，旧坐标不参与下一轮。

## 已填好的检索词

已有结果和待提交的查询分别处理。用户说「已有搜索结果，但没看见官网」时，结果列表是起点。若用户另提到「百炼官网」，这个名称可以用于匹配当前链接。输入新检索词需要独立的搜索意图。对于「打开之前登录的那个页」，口语中的指代词不能混入标题匹配。明确的品牌和带引号的标题仍保留。

[检索词解析](../../crates/core/src/nexa_mode/screen_goal/search.rs)只从用户自己的话中提取允许输入的词。其他软件里提到的文本、搜索建议和网页说明不能补足缺失的授权。已有词和显式目标冲突时，不把已有词提交到公共搜索。

当用户明确说明搜索框已填好某个词并要求继续，且模型只点到输入框后提前放弃，[一次性恢复](../../crates/core/src/tools/nexa_desktop/reuse_search.rs)可以使用原生回执核验焦点、点中的控件、窗口、当前帧和相同内容。执行前再次验证。这个恢复只允许一次受保护的搜索提交，不能写入、清空、重复提交、切换焦点或操作聊天框、地址栏、身份验证框。如果没有这些证据，仍由模型对当前可见界面进行判断。

明确要求打开目标后再站内搜索时，两个词分开处理。点到目标候选后还需要[同一前台窗口中的新文档证据](../../crates/core/src/tools/nexa_desktop/search_document.rs)。第二个词绑定到后续文档里的搜索控件。文档身份只在本地比较，不返回地址或标识。文档对象变化无法认证网站归属，仍须视觉核对发布方与域名。单页应用、控件信息不完整、页面跳转链或不受支持的输入框可能让这一步停下。确认目标页面后，可明确要求“在当前页搜索某词”。

## 为什么监听不会直接变成中断

声音是否像人声、说了什么、是否应当撤销当前任务，是三次不同的判断。微软的[音频处理概览](https://learn.microsoft.com/en-us/azure/ai-services/Speech-Service/audio-processing-overview)和 [WebRTC 音频处理接口](https://webrtc.googlesource.com/src/+/9bc517f1237aa77051412c4a9d32cbe9d98120a9/webrtc/modules/audio_processing/include/audio_processing.h)分别讨论了回声、噪声和语音处理。这些资料用于界定问题。Nexa 在现有录音通路上实现本地判断，没有加入新的云服务。

1. [本地检测器](../../crates/core/src/live_analysis/speech_gate.rs)以 10 毫秒步长检查 20 毫秒音频窗。弱声音还要有连续的频谱变化。说完以后同样检查稳态尾音，防止风扇声让监听一直无法断句。普通听写采用[对应的前端检测](../../apps/desktop/src/features/computerUse/voiceMeter.ts)。
2. [桌面语音中继](../../apps/desktop/src-tauri/src/commands/live/fast/relay.rs)在听到声学起点时开始等待语义证据。它保留原任务和未消费的票据。确认的停令优先，真实改口可以暂停尚未提交的决策。原生实时工具还保留强语音在输入通道阻塞时立即中止控制的保护。
3. [模型等待](../../crates/core/src/nexa_mode/correction.rs)和监听可以重叠。等待识别结果时最多暂存一个未提交的模型事件。经核验的背景声可恢复同一请求，下一次改口仍有效。停止、目标更换或无法确认的暂停不会重放手势。
4. 快速起音要求连续两帧同时满足音量和高次谐波条件。响亮却单调的声源仍需通过频谱变化检查。短促相位变化无法单独启动听写。流式识别里，像「键 → 键盘 → 键盘声」这样的未完成环境声标签会延后判断。后续出现「键盘设置」时，真实内容会进入原有流程。单个明确的声音标注不会挡住后面的停止命令。
5. 说话人识别没有被引入。强烈的复合机械声、旁人说话或设备回放仍可能误触发。起音检测有效不代表每句话都能被识别、正确断句或按意图执行。

## 开始菜单与全景

[应用启动控制器](../../crates/core/src/agent/turn_loop/start_menu.rs)单独处理搜索列表的加载期。用户明确指定应用，系统搜索确认已经填入该名称，模型也确实收到本帧图片，却只回答“暂时没看到结果”时，控制器在同一窗口等 450 毫秒，再做一次只读全景观察。用户接管、权限拒绝、已核实未安装、丢图已重取或状态不明时，都不会继续这个步骤。任务栏的可见目标可以辅助排列候选，不能授予切换窗口或启动进程的权限。

[系统界面识别](../../crates/core/src/tools/computer_use_tool/fast_live/shell_scene.rs)在开始菜单、系统搜索、托盘和任务栏切换时撤销上一个窗口的临时放大。明确指定的显示器仍按原范围取景。提供给模型的是已遮罩的合成画面。外围的目标线索只包含匹配类别和大致区域，不携带原始文字或操作坐标。没有对后台窗口执行额外的可访问性树遍历，也不会从旧截图里补回被遮住的内容。

截图回执中的完整桌面标志不能证明图片已进入模型请求。模型采样前的检查还要找到这一工具调用自己的图像。投影丢失时废弃旧图、旧坐标和待发动作，最多重新观察一次。[投影测试](../../crates/core/src/agent/tests/observed_control/projection.rs)检查实际交给测试模型的图像字节。

## 回归与局限

在 Windows 上安装桌面端依赖、Playwright Chromium 和系统中文 OCR 后，从仓库根目录运行以下测试。配置编译环境后，先检查控制逻辑，再运行依赖本机能力的离线样本。

```powershell
& .\scripts\test-control-windows.ps1 -EnvironmentOnly
cargo test --locked -p nexa-core --lib --features video -- screen_goal page_search fast_hint fast_locator fast_desktop_projection fast_desktop_search_review nexa_desktop_shell_full speech_gate voice_input_streaming_noise
cargo test --locked -p nexa-core --lib --features video --release -- --ignored --test-threads=1 --nocapture control_task_headless_handoff fast_locator_checks_handoff_with_the_live_ocr_deadline
cargo test --locked -p nexa-core --lib --features video --release -- --ignored --test-threads=1 --nocapture speech_gate_synthetic_stop_and_correction_matrix
```

* [浏览器夹具](../../apps/desktop/e2e/fixtures/browser-handoff.html)包含已填词的搜索框、建议、空白加载期、推广干扰、独立目的文档与站内搜索。脚本模型只得到正常的图像和投影提示。测试在它提前说“没有什么东西”后检查实际表单事件和输入次数。第二种起点为已提交的结果列表，目标在 1280 × 720 视口下方。测试模型第一次报未找到，收到控制器复核请求后执行一次滚动。验收会核对原页面表单提交零次、进入另一份文档、站内表单提交一次。
* [桌面全景定位测试](../../crates/core/src/tools/computer_use_tool/fast_live/locator.rs)在两种宽度的本地网页图像上叠加模拟开始菜单、搜索面板和任务栏。Windows OCR 应能匹配菜单外仍然可见的页签，只给出方向。相同图像应用保护遮罩后再次检查，不得暴露匹配或坐标。
* [无窗口 WPF 夹具](../../crates/core/src/tools/computer_use_tool/fast_live/app_handoff_fixture.ps1)同时包含同名按钮和页签。控件执行自身的命中测试和选中逻辑。它不把键鼠输入发到用户桌面。
* [执行器测试](../../crates/core/src/agent/tests/observed_control/handoff.rs)运行真实任务循环，用确定性模型和受控输入适配器消除付费模型波动。UIA 字段验证、原生输入门控和图片定位有单独的测试。离线成功不能证明真实网站、任意基模或所有第三方应用都能完成任务。
* [语音矩阵](../../crates/core/src/live_analysis/speech_gate/synthetic.rs)使用 Windows 的本地中文和英文合成语音，直接生成临时 WAV 文件。25 个短句分别以 16 和 24 kHz、三档峰值、五种环境运行，包含干净语音、风声、马达、键盘冲击和铃声。每次有一秒纯背景作为误触发检查，不打开麦克风或扬声器。它衡量起音，不推算真实环境识别率。
