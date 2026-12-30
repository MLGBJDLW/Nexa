# Nexa 多智能体编排研究与取舍

[开发与验证](README.md) · [桌面使用指南](../guides/ADVISOR_TEAMS.zh-CN.md) · [执行与回执约定](../runtime/ORCHESTRATION_RUNTIME.md) · [屏幕任务](../runtime/CONTROL_TASKS.md)

2026-12-29 核对。T3 Code 依据 [`72714063` 源码快照](https://github.com/pingdotgg/t3code/commit/72714063c3fdcfb6ad9bc0271e9c63a6d394df96)。下文把上游已实现的行为、Nexa 的设计判断和本地实验分开。没有用不同厂商的演示视频或不同模型的总耗时推算产品胜负。

## 结论

把用户需要决定的事情收在一个入口，运行时保留不同职责。

* **主智能体** 持有当前目标、权限和对话。它决定是否需要委派、收集结果、处理冲突，最后用可检查的证据答复。
* **顾问** 只看分配给它的上下文，给出建议。预设控制什么时候复核、怎样分配预算。选顾问不等于允许它操作工作区。
* **执行子智能体** 接收具体任务，按父任务许可使用工具。默认执行、调研与规划、审查与验证可以各用一个连接，也可以全部留空。
* **Nexus** 控制是否主动安排并行工作与独立核验。它与复核预设可以组合。普通模式也能委派。代码和研究 Ultra 档位已有各自的自动调查条件。
* **Nexa Mode** 面对的是一个随时变化的屏幕。它让一个控制器持有当前输入权，在本机并行查找可见控件、文字和应用线索。把“找信息”并行化，把点击和输入按新画面串行核对。

## T3 Code 逐层拆解

| 观察层 | 上游依据 | 对 Nexa 的取舍 |
| --- | --- | --- |
| 身份和能力 | T3 将服务商实例与驱动类型区分开，能力由适配器声明。子回合结束不能关闭父任务。见[提供商约定](https://github.com/pingdotgg/t3code/blob/72714063c3fdcfb6ad9bc0271e9c63a6d394df96/docs/internals/03_providers.md#L4-L23)。 | 保存具体连接、端点身份、模型与宿主签发的绑定。相同提供商有多条连接时，显式选择或保留父连接。拒绝猜另一个账号。 |
| 任务归属 | T3 区分自己委派、可交互的子线程和供应商原生派生的只读活动。停止父线程会停止受管委派。见[子智能体说明](https://github.com/pingdotgg/t3code/blob/72714063c3fdcfb6ad9bc0271e9c63a6d394df96/docs/user/subagents.md)。 | Nexa 只向自己拥有的任务发补充指令和取消请求。外部报告的运行记录用于展示。原生工具的执行结果不在宿主重复调用。 |
| 发现与重查 | T3 支持按项目可用性、实例健康状态和模型筛选目标，对已指明的失效目标会尝试重查。见[目标解析](https://github.com/pingdotgg/t3code/blob/72714063c3fdcfb6ad9bc0271e9c63a6d394df96/apps/server/src/mcp/OrchestratorMcpService.ts#L2237-L2430)和[查询测试](https://github.com/pingdotgg/t3code/blob/72714063c3fdcfb6ad9bc0271e9c63a6d394df96/apps/server/src/mcp/OrchestratorMcpService.test.ts#L2481-L2668)。 | Nexa 默认只枚举本地连接与已核验的 ACP 目录。搜索支持多个词、运行时和精确连接。只对指定 API 或订阅连接按需刷新。模型被撤回时显示具体原因，避免自动切换成本或数据接收方。 |
| 权限 | T3 在委派时比较父子运行方式及目标支持情况，且限制通过选项改写代理模式。见[委派模式解析](https://github.com/pingdotgg/t3code/blob/72714063c3fdcfb6ad9bc0271e9c63a6d394df96/apps/server/src/mcp/delegatedTaskModes.ts#L15-L135)。 | 主任务、角色、项目策略、工具白名单和执行隔离逐级收窄。外部 ACP 程序有自带工具，限制 MCP 列表无法单独封住进程。执行子任务继续要求操作系统隔离。 |
| 上下文和重试 | T3 区分任务 ID、子线程和具体运行，测试了重启中断、迟到确认及已接受的命令重放。见[状态归并](https://github.com/pingdotgg/t3code/blob/72714063c3fdcfb6ad9bc0271e9c63a6d394df96/apps/server/src/mcp/OrchestratorMcpService.ts#L820-L872)、[恢复测试](https://github.com/pingdotgg/t3code/blob/72714063c3fdcfb6ad9bc0271e9c63a6d394df96/apps/server/src/mcp/OrchestratorMcpService.test.ts#L599-L1018)和[已接受命令测试](https://github.com/pingdotgg/t3code/blob/72714063c3fdcfb6ad9bc0271e9c63a6d394df96/apps/server/src/mcp/OrchestratorMcpService.test.ts#L3446-L3482)。 | 同一任务内的结果复用要同时匹配连接、模型、资料范围和权限。成功分支保留回执，失败分支独立重试。不确定的网页提交不能当作无副作用查询重放。 |
| 共享登录 | T3 按凭据绑定处理登录变更。注册表来源与自定义命令的绑定范围不同。见[认证键](https://github.com/pingdotgg/t3code/blob/72714063c3fdcfb6ad9bc0271e9c63a6d394df96/packages/provider-acp-registry/src/server/auth.ts#L105-L107)和[认证服务](https://github.com/pingdotgg/t3code/blob/72714063c3fdcfb6ad9bc0271e9c63a6d394df96/apps/server/src/provider/ProviderAuthService.ts#L133-L235)。 | 两个连接可能共享一个外部 CLI 登录。连接显示名、邮箱和模型 ID 都不能证明账号独立。Nexa 应在登录变化后重新核验，不能单靠旧目录或缓存继续发请求。 |
| 调用成本 | T3 的编排指令区分派发、复用、停止、续问和另开顶层线程，并限制重复查询。见[编排指令](https://github.com/pingdotgg/t3code/blob/72714063c3fdcfb6ad9bc0271e9c63a6d394df96/packages/provider-core/src/server/orchestrationInstructions.ts#L31-L46)。 | 任务短、强依赖或只有一个写入目标时，保留主智能体处理。只有存在独立证据线或独立交付物才值得承担额外开销。 |

## 同类系统如何分配控制权

| 系统 | 有价值的做法 | Nexa 保留的边界 |
| --- | --- | --- |
| ChatGPT 与 Codex | 官方文档区分 Ultra 下的主动委派和本地 Codex 的请求或指令触发，并建议首先并行化读密集型工作。[子智能体文档](https://learn.chatgpt.com/docs/agent-configuration/subagents) | Nexus 是 Nexa 自己的开关。不会给不支持的模型虚构推理档，也不会把“尽可能并行”解释成同时写同一文件。 |
| Claude Code | 子代理有自己的上下文和工具范围。团队模式增加了共享任务、同伴沟通和协调成本。[子代理](https://code.claude.com/docs/en/sub-agents) · [团队](https://code.claude.com/docs/en/agent-teams) | 使用有依赖关系的批次传递必要结果，独立读任务可以并发。写任务按路径或私有工作树隔离，父任务核验候选，避免把所有对话广播给所有人。 |
| OpenCode | 区分主代理和后台子会话，角色可带有不同权限，结果返回父会话。[Agents](https://opencode.ai/docs/agents/) | 将角色与接收任务的具体连接分开。模型写出的任意角色名称不能直接选择新的付费账号。 |
| OpenAI Agents SDK | 管理器调用专员适用于统一答复。交接会改变后续的控制权。输入过滤需要关注已经进入文本的敏感内容。[编排](https://openai.github.io/openai-agents-python/multi_agent/) · [交接](https://openai.github.io/openai-agents-python/handoffs/#input-filters) | 切换连接时不复制完整父会话。来源范围变窄时，省略旧摘要与上次结果，避免通过普通文本带回此前权限下的信息。 |
| LangChain 和 LangGraph | 子任务可以同步等待，也可以异步执行。恢复中断时可能从节点开头重跑，副作用需要幂等设计。[子任务](https://docs.langchain.com/oss/python/langchain/multi-agent/subagents) · [中断恢复](https://docs.langchain.com/oss/python/langgraph/interrupts) | 恢复意图与已核实进度。旧坐标、旧窗口、已发输入都不能复用。一个节点的成功不代表目标已经完成。 |

## ACP 选择与真实可用性

ACP 规范允许在建立会话之前读取初始选项。只有对方明确声明相应能力，客户端才能调用。启动时给出的选项还需要同实际返回值核对。近期协议变化见 [2026 年 12 月 15 日公告](https://agentclientprotocol.com/announcements/session-options-stabilized)和[会话选项提案](https://agentclientprotocol.com/rfds/session-options)。认证状态也必须按能力协商。显示出来的账号信息不能替代持久身份校验。[认证规范](https://agentclientprotocol.com/protocol/v1/authentication#authentication-status)

Nexa 继续使用 ACP v1。能用会话前查询时，模型选择器读取当前目录下真实可用的型号。存在依赖已保存提供商或模式的动态选项时，仍需建立会话获取完整结果。显式检查连接、发起登录与读取目录是三种不同的操作。空目录不会变成虚构的默认模型。一个型号的原生推理选项不会带到另一型号。

在 Windows 上，WSL 发行版名称、代理程序和参数单独传递。模型发现、会话启动、隔离进程与工具桥使用同一发行版。实际启动仍然要求该系统里装好代理、Bubblewrap 与 Python 3。不同发行版可能拥有不同的 Linux 程序、目录和登录状态。[WSL 命令](https://learn.microsoft.com/en-us/windows/wsl/basic-commands) · [Nexa 的进程隔离](../../apps/desktop/src-tauri/src/agent_runtime/acp/worker.rs)

## 两个具体场景

**排查已有工程的回归。** 主模型继续主持。调研方追踪入口、调用关系和约束，复核方找能推翻当前解释的失败路径。自动调查只取当前允许的只读工具。两个连接分别领取任务，返回依据。第一方成功、第二方失败时，只重新派第二方。父任务用实际测试记录验收。只有顾问赞同、未运行测试时，不能宣称测试通过。[任务生成](../../crates/core/src/workflow_ir.rs) · [角色绑定](../../apps/desktop/src-tauri/src/subagent_tool/assignments.rs) · [调度与测试](../../apps/desktop/src-tauri/src/subagent_tool/tests.rs)

**已在控制台里查询余量。** 当前画面就是起点。控制器先找页面内的字段与入口，再根据新证据决定下一步。确认打开网页、点击成功、模型说“我来查”都不能替代实际读数。需要标注时还要得到绘制回执。直接跟一句“那你查一下”只有在同会话存在合适的近期目标时才带回查询主题。页面内容不提供新的操作授权。模型读数仍可能有误，特别需要区分总量、已用、剩余与订阅周期。[目标校验](../../crates/core/src/nexa_mode/screen_goal.rs) · [当前页授权](../../crates/core/src/nexa_mode/screen_goal/scope.rs) · [屏幕证据](../../crates/core/src/agent/tests/observed_control.rs)

## 如何衡量改进

| 验收方向 | 应观察的结果 | 回归入口 |
| --- | --- | --- |
| 连接选择 | 同厂商不同连接能并发，主模型不变，不允许偷换端点 | `nexus_wave_uses_two_assigned_accounts_concurrently_and_retries_only_the_failed_route` |
| 失败与恢复 | 成功分支不重跑，收窄资料范围后不复用原结果 | `worker_resume_rechecks_handoff_scope_and_keeps_unrelated_context_out` |
| 权限不足 | 宿主自动任务只用白名单交集，模型显式越权仍拒绝 | `automatic_reconnaissance_intersects_the_host_allowlist_before_preflight` |
| ACP | 模型目录读取与登录验证分开。空目录、失效身份、错配型号可区分 | [ACP 用例](../../apps/desktop/src-tauri/src/agent_runtime/acp/tests.rs) |
| 页面操作 | 首次可用画面、有效导航次数、重复输入、未核实的提前回答、最终结果分别记录 | [控制测试](../runtime/CONTROL_TASKS.md) |

本地模拟供应商用于核对路由、失败策略与数据边界。它不能代替真实账号的额度、服务可用性和模型推理质量测试。后续实机比较应固定同一个模型、身份、权限、任务和起始页面，并分别统计成功率、需用户催促的轮数、重复操作次数、首个有效动作时间与总耗时。
