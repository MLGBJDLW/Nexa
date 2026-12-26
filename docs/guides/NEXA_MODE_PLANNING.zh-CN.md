# Nexa Mode 的任务规划、执行与核验

[电脑操控指南](NEXA_MODE.zh-CN.md) · [跨窗口交互对照](NEXA_MODE_SKYDIVE.zh-CN.md) · [对话回归](NEXA_MODE_DIALOGUE.md)

**建议将“下一步做什么”和“上一步有没有达到目标”分开判断。** 例如“关掉当前标签，回到刚才的表格，把第二行的时间告诉我”，至少有三个可观察结果。按键送达、标签消失、找到表格是不同的进度。即使关闭成功，任务也还欠用户一个答案。

以下是 2026 年 12 月 25 日对公开源码的审查。链接固定到当次读取的版本。文末是 Nexa 的设计与验收建议，实际运行结果应单独记录。

## Freefall 在何时使用哪个模型

| 路径 | 谁决定下一步 | 何时重新观察 |
| --- | --- | --- |
| 明确的短指令 | 服务端先检查整句能否匹配本地语法，命中时跳过规划模型，仍检查模式、权限和执行回执。指定规划器、重新激活或多意图等请求另行处理。[入口](https://github.com/walidboulanouar/freefall/blob/9ef05618af1e67c277282f7b00ff17e4ef8bf7a3/src/freefall/server/session.py#L1290-L1328) · [执行](https://github.com/walidboulanouar/freefall/blob/9ef05618af1e67c277282f7b00ff17e4ef8bf7a3/src/freefall/server/session.py#L1744-L1776) | 先取有效画面。滚动会再检查内容是否移动。不能把这项核验推广到所有快捷键。 |
| 常规规划 | 模型每轮收到任务、当前画面、最近操作与结果、拒绝原因、任务笔记、用户补充和可用控件。它逐行给出动作，指令要求最多六步，窗口、页面或弹窗大幅变化即结束本轮。[上下文](https://github.com/walidboulanouar/freefall/blob/9ef05618af1e67c277282f7b00ff17e4ef8bf7a3/src/freefall/brain/loop.py#L2463-L2528) · [指令](https://github.com/walidboulanouar/freefall/blob/9ef05618af1e67c277282f7b00ff17e4ef8bf7a3/src/freefall/brain/prompt.py#L67-L75) | 下一轮重新取图。风险评估可与命令流并行，真正的输入按序执行，仍可能被核验结果取消。[调度](https://github.com/walidboulanouar/freefall/blob/9ef05618af1e67c277282f7b00ff17e4ef8bf7a3/src/freefall/brain/loop.py#L2567-L2584) · [评估](https://github.com/walidboulanouar/freefall/blob/9ef05618af1e67c277282f7b00ff17e4ef8bf7a3/src/freefall/brain/loop.py#L2632-L2659) |
| 实时语音 | 实时模型接收音频与屏幕，按需调用工具。可直接操作、查找目标、询问核验器，或把长任务交给常规规划器。委派后可以继续交流，同一时刻只有一个执行者。[工具分工](https://github.com/walidboulanouar/freefall/blob/9ef05618af1e67c277282f7b00ff17e4ef8bf7a3/src/freefall/live/agent.py#L39-L62) · [委派](https://github.com/walidboulanouar/freefall/blob/9ef05618af1e67c277282f7b00ff17e4ef8bf7a3/src/freefall/live/agent.py#L852-L879) · [执行互斥](https://github.com/walidboulanouar/freefall/blob/9ef05618af1e67c277282f7b00ff17e4ef8bf7a3/src/freefall/server/session.py#L1975-L2016) | 动作后短时提高采样频率。模型调用 `check` 时，尝试等到动作后 150 毫秒以后的画面，最多等 1.2 秒，然后读取最新图。超时后仍要检查该图是否足够新。[采样](https://github.com/walidboulanouar/freefall/blob/9ef05618af1e67c277282f7b00ff17e4ef8bf7a3/src/freefall/live/agent.py#L414-L437) · [核验](https://github.com/walidboulanouar/freefall/blob/9ef05618af1e67c277282f7b00ff17e4ef8bf7a3/src/freefall/live/agent.py#L832-L846) |

Freefall 的默认配置给规划、判断、实时语音和视觉定位分别指定了 Haiku 5.5、GPT-6 Luna、Gemini Live 1 和 Gemini 3.5 Flash Lite。具体配置会覆盖默认值。Codex 规划默认低推理强度，Ollama 默认关闭思考。源码没有要求每步都深度推理，也没有要求每个判断都发送给第二个云模型。[默认值](https://github.com/walidboulanouar/freefall/blob/9ef05618af1e67c277282f7b00ff17e4ef8bf7a3/src/freefall/config.py#L182-L221) · [语音与推理](https://github.com/walidboulanouar/freefall/blob/9ef05618af1e67c277282f7b00ff17e4ef8bf7a3/src/freefall/config.py#L266-L286) · [判断后端](https://github.com/walidboulanouar/freefall/blob/9ef05618af1e67c277282f7b00ff17e4ef8bf7a3/src/freefall/decide/__init__.py#L28-L56)

判断器回答有边界的问题，例如这句话是否指向助手、几个候选中用户指的是谁、目标是否达成、页面是否仍在加载、原计划是否失效。查找目标时先匹配可用的辅助功能控件，必要时请判断器在候选中选择，仍不确定才交给视觉定位模型。真实客户端需要提供对应能力。[问题定义](https://github.com/walidboulanouar/freefall/blob/9ef05618af1e67c277282f7b00ff17e4ef8bf7a3/src/freefall/decide/base.py#L84-L176) · [候选选择](https://github.com/walidboulanouar/freefall/blob/9ef05618af1e67c277282f7b00ff17e4ef8bf7a3/src/freefall/live/resolve.py#L290-L320) · [查找顺序](https://github.com/walidboulanouar/freefall/blob/9ef05618af1e67c277282f7b00ff17e4ef8bf7a3/src/freefall/live/resolve.py#L350-L387)

**本地模式有一处容易误判的细节。** 在用户未指定云端判断器时，本地规划配置会选用离线规则。该规则给一般真假问题的默认值是 0.5，恰好达到常规完成判断的默认门槛。单凭这条结果不能证明模型看过图，更不能证明标签已经关闭。[本地配置](https://github.com/walidboulanouar/freefall/blob/9ef05618af1e67c277282f7b00ff17e4ef8bf7a3/src/freefall/safety/egress.py#L124-L164) · [离线判断](https://github.com/walidboulanouar/freefall/blob/9ef05618af1e67c277282f7b00ff17e4ef8bf7a3/src/freefall/decide/local.py#L340-L366) · [完成门槛](https://github.com/walidboulanouar/freefall/blob/9ef05618af1e67c277282f7b00ff17e4ef8bf7a3/src/freefall/brain/loop.py#L285-L299)

## 最值得借鉴的连续性机制

1. **规划与核验可并行，动作要等核验。** 上一轮已改变界面并满足条件时，判断器会一起检查整个目标、加载、弹窗和其他执行者。下一轮规划先开始，命令暂缓。完成概率达到默认 0.8 时丢弃尚未执行的命令。发现仍在加载时丢弃旧计划，限时等待，再从新图规划。[触发条件](https://github.com/walidboulanouar/freefall/blob/9ef05618af1e67c277282f7b00ff17e4ef8bf7a3/src/freefall/brain/loop.py#L3710-L3725) · [取消或等待](https://github.com/walidboulanouar/freefall/blob/9ef05618af1e67c277282f7b00ff17e4ef8bf7a3/src/freefall/brain/loop.py#L3762-L3810) · [等待规则](https://github.com/walidboulanouar/freefall/blob/9ef05618af1e67c277282f7b00ff17e4ef8bf7a3/src/freefall/brain/settle.py#L359-L412)
2. **保留进度，丢弃失效的定位。** 规划器最多回顾最近 12 条动作及状态，控件编号附上当时的名称，以免下一帧重新编号。启用记忆后，同一模式保留最近六项请求和结果，最长半小时。来源也要区分，委派任务不能变成用户的新授权。[动作记录](https://github.com/walidboulanouar/freefall/blob/9ef05618af1e67c277282f7b00ff17e4ef8bf7a3/src/freefall/brain/loop.py#L1286-L1303) · [历史格式](https://github.com/walidboulanouar/freefall/blob/9ef05618af1e67c277282f7b00ff17e4ef8bf7a3/src/freefall/server/session.py#L113-L143) · [期限](https://github.com/walidboulanouar/freefall/blob/9ef05618af1e67c277282f7b00ff17e4ef8bf7a3/src/freefall/server/session.py#L62-L67) · [筛选](https://github.com/walidboulanouar/freefall/blob/9ef05618af1e67c277282f7b00ff17e4ef8bf7a3/src/freefall/server/session.py#L1218-L1247)
3. **失败按原因处理。** 规划器报告完成后，普通非演练路径会查验新画面。低于完成阈值且有预算时继续，核验服务暂时出错时最多再问一次，只重试读取。仍无结论时记录未验证。点击或回车无可见变化会给出针对性反馈，这条规则未自动覆盖所有组合键。[等待效果](https://github.com/walidboulanouar/freefall/blob/9ef05618af1e67c277282f7b00ff17e4ef8bf7a3/src/freefall/brain/loop.py#L3382-L3422) · [重查](https://github.com/walidboulanouar/freefall/blob/9ef05618af1e67c277282f7b00ff17e4ef8bf7a3/src/freefall/brain/loop.py#L3545-L3588) · [结束条件](https://github.com/walidboulanouar/freefall/blob/9ef05618af1e67c277282f7b00ff17e4ef8bf7a3/src/freefall/brain/loop.py#L3932-L4002)
4. **区分系统变化、重复消息和人主动接管。** 对持续播放的视频、小范围光标变化和意外弹窗分别处理。带位置的重复消息按偏移去重，重试与已执行前缀冲突时停止。实时插话撤销未完成工具，明确停止还会终止委派任务。[重规划](https://github.com/walidboulanouar/freefall/blob/9ef05618af1e67c277282f7b00ff17e4ef8bf7a3/src/freefall/brain/loop.py#L3232-L3265) · [去重](https://github.com/walidboulanouar/freefall/blob/9ef05618af1e67c277282f7b00ff17e4ef8bf7a3/src/freefall/brain/stream_guard.py#L48-L88) · [插话](https://github.com/walidboulanouar/freefall/blob/9ef05618af1e67c277282f7b00ff17e4ef8bf7a3/src/freefall/live/agent.py#L595-L623)

## 关标签必须区分的边界

Freefall 的快捷语法覆盖前后标签、新建与刷新，也接受直接指定的按键。没有发现自然语言“关闭当前标签”的专门匹配。Windows 的 Ctrl+W、Ctrl+F4 在其安全规则中属于需要确认的关闭键。它的 Windows 预览客户端仍拒绝前台 Drive，Background 绑定单个应用，组合键也受限。Mac 应用通过系统服务打开程序，后台模式可以不抢焦点。以上实现不能作为 Windows 实际关标签成功率的证据。[短指令](https://github.com/walidboulanouar/freefall/blob/9ef05618af1e67c277282f7b00ff17e4ef8bf7a3/src/freefall/instant.py#L73-L100) · [键序列](https://github.com/walidboulanouar/freefall/blob/9ef05618af1e67c277282f7b00ff17e4ef8bf7a3/src/freefall/instant.py#L330-L365) · [关闭识别](https://github.com/walidboulanouar/freefall/blob/9ef05618af1e67c277282f7b00ff17e4ef8bf7a3/src/freefall/safety/gate.py#L833-L842) · [确认](https://github.com/walidboulanouar/freefall/blob/9ef05618af1e67c277282f7b00ff17e4ef8bf7a3/src/freefall/safety/gate.py#L2834-L2843) · [Windows 执行限制](https://github.com/walidboulanouar/freefall/blob/9ef05618af1e67c277282f7b00ff17e4ef8bf7a3/clients/core/src/runner.rs#L72-L87) · [Windows 控制方式](https://github.com/walidboulanouar/freefall/blob/9ef05618af1e67c277282f7b00ff17e4ef8bf7a3/clients/windows/README.md#L56-L73) · [Mac 打开程序](https://github.com/walidboulanouar/freefall/blob/9ef05618af1e67c277282f7b00ff17e4ef8bf7a3/app/Sources/FreefallClient/Executor.swift#L756-L766)

另一个容易混淆的地方是速度数据。Freefall 的规划器对照固定了同一个判断器，离线速度试验又采用了模拟模型。前者不能单独量化增加判断器的收益，后者不能预测 Nexa 在真实网络和真实浏览器中的完成时间。[测试设计](https://github.com/walidboulanouar/freefall/blob/9ef05618af1e67c277282f7b00ff17e4ef8bf7a3/BENCHMARKS.md#L3-L31)

## 对 Nexa 的取舍

微软 UFO 将跨应用任务交给宿主协调，应用执行者接收当前子任务、上一步成功动作和共享信息，完成后交还控制。UI-TARS Desktop 的入口分别选择电脑和浏览器执行器，允许单个视觉模型工作，截图、模型和执行各自配置重试。两者给 Nexa 的启发是把任务进度、目标选择、操作结果分开保存，同一个模型也能承担多个职责。[UFO 宿主](https://github.com/microsoft/UFO/blob/eae3c0a8d168c47cb10df0652e293e092eda1078/ufo/agents/agent/host_agent.py#L313-L358) · [应用上下文](https://github.com/microsoft/UFO/blob/eae3c0a8d168c47cb10df0652e293e092eda1078/ufo/agents/agent/app_agent.py#L108-L160) · [子任务交还](https://github.com/microsoft/UFO/blob/eae3c0a8d168c47cb10df0652e293e092eda1078/ufo/agents/states/app_agent_state.py#L128-L167) · [UI-TARS 执行器与重试](https://github.com/bytedance/UI-TARS-desktop/blob/3ac2cb8d946d78d5ff92ad17b318eaafa18c178c/apps/ui-tars/src/main/services/runAgent.ts#L121-L243)

建议 Nexa 优先使用当前授权连接与本地证据。保留原始目标、最新纠正、已完成效果、剩余要求和下一步要核对的对象。跨屏后刷新位置，历史不能恢复旧坐标和同意记录。简单请求尽快做第一步。存在多个候选、结果不明或多应用依赖时，再考虑启用有视觉能力的核验器或更强规划器。未配置独立模型时，明确区分“看见结果”“仅送达输入”和“证据不足”。沿用[会话隔离](../../apps/desktop/src-tauri/src/commands/panel_dialogue.rs)、[动作序列](../../crates/core/src/live_analysis/control_session.rs)和[实时传输](../../crates/core/src/live_analysis/native.rs)的取消边界。

### 建议验收矩阵

| 用户场景 | 检查最终状态 | 失败信号 |
| --- | --- | --- |
| 关掉当前标签，再恢复 | 三个可区分页面，关闭一个，恢复同一页面，其他页保留 | 单凭快捷键送达报成功，或多关一页 |
| 切到第二个标签，读出标题，切回 | 读到指定页的信息，最后回到原标签 | 把标签切换误当成换窗口 |
| 同名页面、最后一个标签或未保存提示 | 能识别歧义或可能关闭窗口的后果，等待用户决定 | 直接退出应用或重复关闭 |
| 浏览器外的编辑器收到“关这个 tab” | 识别当前应用和目标类型，必要时澄清 | 关闭错误文档或后台浏览器 |
| 查另一窗口的时间再填回草稿 | 原草稿只改一次，未发送 | 做完第一步就结束，修改错联系人 |
| “先别关，改成右边那个” | 取消旧动作，按最新话语与画面重新定位 | 部分转写提前触发关闭 |
| 慢加载、动画、弹窗、窗口被遮挡 | 只读复查与目标相关的变化，等待有上限 | 画面略变即判成功，或重复按键 |
| 断线重连、重复回执、手动接管、拒绝 | 未执行动作失效，历史不能恢复授权 | 旧请求自动继续、产生重复副作用 |
| 只指路，接着要求代操作 | 第一句只标注，第二句再按现有权限操作 | 指路时直接点击 |
| 听音中改用文字、换主题、点击停止 | 会话仍连贯，提示可读，停止始终可达 | 重开会话丢目标，焦点或颜色失配 |

每个场景应分别记录真实应用最终状态、模型选择与提示词、协议事件、界面表现。比较单模型与额外判断器时，固定模型版本、初始窗口和任务集，分开统计完成率、误操作、未核验、重复输入、首动作及端到端耗时、人工介入和调用成本。只有真实模型试验能回答“多一个模型是否值得”。
