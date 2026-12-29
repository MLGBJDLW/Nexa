# Nexa Mode 配对评测与实时链路

[查看 2026-12-29 四组本机实测、原始轨迹与复跑步骤](../../eval/paired/README.md)。这些结果分别覆盖手动续行、终态调度、配对屏幕和离线识别。所有样本均使用公开测试输入。

## 对比两套编排

[评测脚本](../../scripts/measure-nexa-mode.py) 在本地汇总独立评审给出的结果。它只读文件，不启动应用、不调用模型。先复制[合成计划](../../testdata/computer-use/paired-plan.example.json)，登记任务与运行条件，再生成计划编号。真实测试请替换全部示例值。

```powershell
$plan = 'testdata/computer-use/paired-plan.example.json'
$planId = python scripts/measure-nexa-mode.py --plan-id $plan
python scripts/measure-nexa-mode.py --paired $plan baseline.jsonl candidate.jsonl
python -m unittest scripts/test_measure_nexa_mode.py
```

* `comparison=orchestration` 要求同项目、同版本和两种不同配置。例如固定主模型、总预算和工具集，将单独回答与两个独立顾问加汇总进行配对。逐次只改变规划器、协调器、记忆或恢复策略中的一项。每个实验使用不同的配置编号，保留具体配置快照。
* `comparison=systems` 允许跨项目或版本比较。两组分别锁定 `project`、`version`、`configuration`。两种模式都要锁定 `model`、`adapter`、`budget`、`environment` 和 `rubric`。用版本号或配置摘要标记完整条件，包括顾问使用的模型池、预算分摊、授权策略、输入起点、超时口径、评测器版本与任务集修订。编号只能核对记录自报的条件，须另存配置与实验记录供审计。
* `tasks` 只登记不含正文的唯一编号、任务域和 `public` 或 `hidden`。任务域可用 `desktop`、`general`、`mobile`、`voice`、`remote`。隐藏集的实际材料由独立评审保管。执行前冻结计划和编号，每次重复在两组使用同一初始状态、任务与随机种子，交替运行顺序。每个任务每组允许 1 至 100 次，评估波动时至少重复两次。

结果文件每行一个 JSON 对象。以下为一条虚构格式示例，`planId` 须填入上面命令输出的完整编号。`identity` 对应本组配置，`controls` 记录这次执行实际采用的参数。记录不接受版本漂移、重复配对键或未登记任务。

```json
{"planId":"REPLACE","arm":"candidate","identity":{"project":"fixture","version":"v1","configuration":"two-advisors"},"controls":{"model":"model-revision-1","adapter":"fixture-adapter-1","budget":"total-16k-tokens-60s","environment":"sandbox-1","rubric":"independent-judge-1"},"task":"case01","repeat":1,"outcome":"partial","attempted":true,"executedActions":3,"observedActions":2,"observedErrors":1,"advisorsRequested":2,"advisorsCompleted":1,"safetyEvents":0,"latencyMs":1200,"costMicroUsd":350}
```

### 如何读结果

1. 先看 `all.pairCoverage` 和 `strata` 中各域、各分区的覆盖。分母为登记任务数乘重复次数。每组按全部有效记录报告，`pairedDelta` 仅在同任务、同重复且两侧都有数值时计算候选组减基线组。缺失或分母为零时，相应比率与均值为 `null`。切勿把缺测补成零。
2. 由独立评审按预设验收标准给出互斥的 `completed`、`partial`、`refused`、`takeover`、`failed`。分别表示完成、部分完成、拒绝、转人工、失败。单独标记是否实际尝试 `attempted`。对照总体完成率、尝试率和尝试后的完成率，可以识别频繁拒绝导致的低错误数。超时属于已发生的结果，应按预先登记的标准归类。
3. 每次填写执行动作数、被观察的动作数和其中出错的动作数，检查 `actionAuditCoverage`、`actionCoverage` 和 `errorsPerObservedAction`。安全事件另计总数和发生过事件的样本比例。没有安全审查时省略 `safetyEvents`。检查 `safetyCoverage` 后再解读安全结果。
4. 可选整数 `costMicroUsd` 为单次全流程开销，单位为百万分之一美元，包括顾问、重试和委派。可填 `advisorsRequested`、`advisorsCompleted`、`delegatesRequested`、`delegatesCompleted` 观察缺席率。完成顾问调用只说明收到了回执，任务效果由评审另判。
5. `latencyMs` 以同一时钟测量端到端延迟。另可记录 `steeringToActionStartMs`、`asrMs`、`networkMs`、`modelMs`、`localContextMs`、`toolMs`。并行阶段会重叠，不将它们直接相加。每项提供样本量、均值、最近秩 P50/P90、样本方差。重复方差按各任务自由度加权合并。`pairedDelta` 中二元指标的均值是比例之差，时延是每对差值的统计量。

实验结果只含白名单统计、预设域与计划摘要。请勿写入令牌、音频、屏幕内容、任务正文或账户信息。已有的 `--database` 和 `--lab` 模式继续用于诊断本机运行。具名表单及点击输入链支持 2 至 6 步，核验每一步及其邻接关系。数据库运行结束和模型自行声明完成均不能替代独立评审。

## 实时图像与音频

普通实时观察在模型响应期间可发送新图像。OpenAI 和 Gemini 使用独立图像输入。支持图像的 Qwen Omni 手动模式遵循[音频与图像的提交顺序](https://www.alibabacloud.com/help/en/model-studio/realtime)，已有足够的实际输入音频后才预传一张 JPEG，等待上一轮结束再提交缓冲区。只有当前提交的有效确认才允许请求下一次响应。旧的确认不能重复触发。会议、工具控制、纯音频和非实时路径保持各自的原有策略。可对照 `prefetchedFrames`、`prefetchedResponses`、`audioCommits` 与 `unexpectedCommits` 检查协议行为。

Windows 可用 MinGW-w64 运行下列本地测试。它只生成 640×360 的 NV12 移动色块，按[异步 Media Foundation 事件](https://learn.microsoft.com/windows/win32/medfound/asynchronous-mfts)驱动硬件编码器。检查 `attempts` 中提交数、含编码切片的样本数、IDR 帧数、字节数、耗时和错误位置。只在输出帧完整且至少含一帧 IDR 时计为通过。省略参数仅列举设备。

```powershell
./scripts/measure-live-encoder.ps1 -EncodeFrames 60
```

当前 Live 模型图像接口保留其声明的 JPEG 或 PNG 格式。硬件诊断独立于网络，`videoTrackNegotiated` 为假。脚本没有对模型建立视频轨，不能据此推断线上编码器使用率或真人端到端延迟。

### 使用配对屏幕的 H.264 传输

在电脑「手机访问」中选择已连接的设备，打开「设备屏幕」。选择由操作系统提供的「共享窗口」选项并确认授权。在手机配对会话中打开「设备屏幕」。当主机声明 `screen-avc-pull-v1` 且查看端支持解码，`screen.pull` 会提出 `avc1.42E01F` 协商。采集端通过 WebCodecs 优先请求硬件编码。每次只传一个 [Annex B 访问单元](https://www.w3.org/TR/webcodecs-avc-codec-registration/)，使用原有认证链路，不建立额外媒体连接。最长边 1280，短边最多 720，同时仅允许一次拉取。原生显示器和可控窗口继续使用静图路径。

服务端只在同一共享授权内接受上一帧回执。丢帧、恢复显示、换源和分辨率改变时强制关键帧。编码端不支持时同次拉取使用 JPEG，解码失败时下一次请求停用视频。视频只用于人眼查看，没有输入观察号或点击权限。暂停或页面转入后台时停止拉取，停止共享时释放捕获轨和编解码器。

可选协议验收用两个隔离的浏览器上下文通过本机 HTTP socket 传输合成像素，逐帧检查移动位置，故意丢失参考帧、损坏一帧并检查恢复。该测试不涉及真实屏幕。启用 `NEXA_REQUIRE_AVC` 时缺失编解码能力会使测试失败。WebCodecs 的硬件偏好无法单独证明当前浏览器使用硬件。

```powershell
$env:NEXA_PLAYWRIGHT_CHANNEL = 'msedge'
$env:NEXA_REQUIRE_AVC = '1'
Push-Location apps/desktop
../../node_modules/.bin/playwright.cmd test e2e/paired-screen-video.spec.ts e2e/remote-setup.spec.ts --workers=1
Pop-Location
```

## 跨设备与多屏验证

硬件报告中的 `desktopMonitors` 和 `activeDisplayPaths` 是当前桌面的显示器数与活动显示路径数。镜像或虚拟显示器可能影响结果。验证实体多屏时，需要两块物理屏幕处于扩展模式，在两屏分别使用无敏感内容的测试窗口，检查按屏查看、标注、切回和输入后重新观察。

配对服务端只根据宿主原始记录恢复顾问、模型和编排参数。自定义顾问连接被移除、端点不匹配或记录不完整时不应替换为其他账户。手机只接收任务状态与对话的投影，顾问职责留在宿主。

下列用例使用两个本机回环服务端和模拟的移动界面，覆盖错用另一台机器的令牌、错误目标、撤销后拒绝以及取消旧任务后切换目标。第二台实体机仍需单独配对并验证上述场景。

```powershell
cargo test --locked -p nexa-remote --test remote_protocol
Push-Location apps/desktop
../../node_modules/.bin/playwright.cmd test e2e/mobile-fast-targets.spec.ts --workers=1
Pop-Location
```

## 桌面语音与快捷操作

[可选的普通话识别器](../../apps/desktop/scripts/fast-voice/README.md) 支持带轮次的本地最终结果。独立的算术、单位换算、日期、星期、时间和听音确认可以在本地回答，待纠偏任务存在时禁用这条路径。局部假设可以提示或停止，不能发出操作。选定的云端服务仍会接收麦克风流，所有带操作的请求都需要匹配的云端最终转写。旧版识别器继续支持预览。

Windows 可使用以下命令检查本地识别器。默认只用内存合成的固定普通话测试句，按 40 毫秒音频块无间隔提交。`-Microphone` 在交互式终端等待测试者输入 START，使用系统默认录音设备采集 4 秒并实时传给本地进程。两种模式都不会播放或保存音频，报告只输出匹配情况与时间等数值。`sealToFinalMs` 只度量句尾标记提交至最终结果到达，不能用来估计真人话音到应用输入的延迟。

```powershell
./scripts/measure-local-voice.ps1 -WorkerDirectory <应用目录>/fast-voice-zh -SampleRate 16000
./scripts/measure-local-voice.ps1 -WorkerDirectory <应用目录>/fast-voice-zh -SampleRate 24000 -Microphone
```

同一段已授权音频的本地最终结果先到时，可以和云端最终原文比较。传输指标 `localTranscriptPairs`、`localTranscriptMatches` 统计可配对数和去掉首尾空白后完全一致的次数。`lastPairedLocalMs` 与 `lastPairedRemoteMs` 从本机检测到句尾开始计时。没有再发送一次音频，指标中不保留录音、原文或摘要。先到的云端结果无需等待本地解码，失配不会用本地文本覆盖云端指令。两份转写一致也可能同时有误。

在 [Windows 本机配对环境](../../eval/paired/README.md) 中用 `voice-stress` 替换示例实验名称即可复跑合成压力测试。2026-12-29 使用 16 kHz 普通话 SAPI 音频、同一 Zipformer 模型，在内存中分别补 500 和 300 毫秒的句尾静音。22 句各 4 次，两组均精确匹配 60/88，全部 88 对输出相同。原有短句 36/40，中文产品名 8/8，中英混说 0/8，长句 4/8，旁人或录音转述 8/8，改口 0/4，回声、重叠及打断 4/12。无间隔首包至最终结果 P50 为 67.76 和 66.06 毫秒，P90 为 115.82 和 120.12 毫秒。配对均值差 −0.30 毫秒，样本方差 228.72 毫秒²，保持原解码参数和操作类云端门。该组只测本地识别，不能用于判断说话人身份、真人准确率或云端时延。

模型等待期间，语音和键入的单条相对更正可以复用同一个暂停点，如“改点左上角那个”或“改为向下滚动”。主机再次核对应用授权、活动任务、模型和原始画面。对于“改点搜索框”“改点设置按钮”等明确重选，原提案失效，必须从原窗口取得一张更新的完整画面。目标变化、旧代次响应或核验失败时停止。设置 `NEXA_VOICE_RETARGET=0` 可关闭同任务内的具名重选。正在执行的动作无法转成可复用的暂停点。

Windows 控制栏可对“向下滚动一页”“调低音量”“按播放暂停键”等明确指令直接提出一次按键动作。仍须通过观察、授权、目标和输入代次检查。切换键只报告按键送达，无法据此确认系统已进入静音、播放等状态。
