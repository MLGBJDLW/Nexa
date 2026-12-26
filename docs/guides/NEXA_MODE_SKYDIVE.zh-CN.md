# Nexa Mode 跨窗口操作与 Skydive 演示对照

[使用指南](NEXA_MODE.zh-CN.md) · [对话回归](NEXA_MODE_DIALOGUE.md) · 2026 年 12 月 25 日

当前版本采用 Nexa 自有的听音栏和主题样式。最新的跨应用、标签页、语音和视觉定位验证见[本轮验收](NEXA_MODE_VERIFICATION.zh-CN.md)。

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
