# 双工语音与全目录复核

[开发文档](README.md) · [实时会话](../guides/LIVE.md) · [维护流程](MODEL_CATALOG_MAINTENANCE.md) · [本次机器可读结果](../../eval/provider-review-2026-12-29.json)

## 2026 年 12 月 29 日覆盖范围

| 目录 | 范围 | 如何读这些数字 |
| --- | --- | --- |
| [文本、推理、决策与外部智能体](R7_TEXT_MODELS.md) | 43 个文本端点、12 个决策端点，分别有 1,669 和 89 条记录 | 另核对 47 个外部智能体预设和 2 个订阅入口 |
| [绘图、视频、向量](R7_MEDIA_MODELS.md) | 9、5、17 个端点，共 373 条记录 | 保留既有别名、区域、弃用项与不可选协议 |
| [语音识别和语音合成](R7_SPEECH_MODELS.md) | 23 个识别端点、16 个合成端点，分别有 119 和 565 条记录 | 部分服务按音色和语言提供独立 ID |
| [实时双工](../../shared/duplex-provider-presets.json) | 6 条协议路由，30 条模型配置，另有 2 个翻译入口 | 同一模型可在不同服务上使用不同的音色、工具和计费方式 |

前三行共 125 个按能力和区域划分的端点，2,815 条模型记录，含历史记录和待核验项。同一供应商可能占多行。14 个无需密钥的操作目录均返回结果，Deepgram 的识别与合成共用一次查询。其余 111 个端点中，40 个需要凭据，64 个没有适用的操作目录，6 个另有发现入口，1 个需要本地运行时。各分类报告列出官方文档、模型卡、部署限制或缺少公开目录的情形。这里没有计算付费账号的推理成功率。

## 目录与适配器的边界

旧版为实时语音独立实现了实时协议，在 Rust 枚举、模型分支、音色表和前端回退值中各自记录型号，普通目录更新不会同步到它们。现在添加同一协议的新模型时，先编辑 [shared/duplex-provider-presets.json](../../shared/duplex-provider-presets.json)。

- `protocols` 关联账号预设、默认型号、服务型号、区域地址、翻译、来源和生命周期。一个型号的替代项须属于同一路由。旧选择在保存前保持不变。
- `profiles` 声明报文协议、图像输入、函数调用、会话委派、转录、工作区与语音活动检测能力。`voiceSets` 提供音色，`voiceSetsByHost` 根据已经核验的账号主机选择区域列表。自定义音色可填服务商签发的 ID。
- [Rust 目录](../../crates/core/src/live_analysis/catalog.rs)由桌面与 Android 共用。[前端](../../apps/desktop/src/features/live/duplexPreference.ts)读取同一目录。配对设备只能使用宿主实际公布的子集。专用凭据删除或失效时，通话需要重新选择，不能静默借用另一个聊天账号。
- [目录检查](../../scripts/duplex-catalog.mjs)校验默认项、音色、替代型号、日期、账号引用和区域。聊天模型选择器会排除双工专用 ID。新增协议还要实现鉴权、域名校验、握手、音频编码、打断和工具回执，修改 JSON 不能授权向任意地址发送密钥。

## 六条实际路由

| 入口 | 本轮决策 | 协议证据 |
| --- | --- | --- |
| OpenAI Realtime / GPT-Live | Realtime 默认 `gpt-realtime-2.1`，已提交音频的输入转写使用 `gpt-transcribe`。GPT-Live 列表优先 1.2，当前 WebSocket 入口只发音频，可委派会话。旧 Realtime 系列和 GPT-Live 1 分别记录逐型号的截止时间 | [输入转写](https://developers.openai.com/api/docs/guides/realtime-transcription) · [GPT-Live 1.2](https://developers.openai.com/api/docs/models/gpt-live-1.2) · [维护时间表](https://developers.openai.com/api/docs/deprecations) |
| Gemini Live | 新配置优先 `gemini-live-1`。保留 3.8、扩展思考和 4，旧选择可手动升级。Duplex 1 使用独立的 Interactions 报文 | [Live API](https://aistudio.google.com/docs/live-api) · [双工](https://aistudio.google.com/docs/live-api/duplex) · [退役建议](https://aistudio.google.com/docs/deprecations) |
| Qwen Omni Realtime | 北京和新加坡的业务空间专属地址默认用 3.8，普通地域地址默认用 3.5。保留用户已保存的型号。Omni 会话使用指定的内置转写模型。Audio 3.0 和 3.1 使用各自的音色和能力范围 | [WebSocket 接入](https://help.aliyun.com/zh/model-studio/omni-realtime-websocket-access) · [客户端事件](https://help.aliyun.com/zh/model-studio/client-events) |
| Qwen Audio Live | 连接服务使用 `qwen-audio-3.1-live`，会话选 4.0 实时预览版或 3.1 Flash。此处的 Flash 与上一行同名，但会话和音色不同 | [客户端事件](https://help.aliyun.com/zh/model-studio/qwen-audio-live-client-events) |
| Grok Voice | 新增 3.0 和 latest。按所选的 Grok 或 xAI 账号域名发起音频会话。处理累积转写、工具调用和取消 | [语音对话](https://docs.grok.com/developers/model-capabilities/audio/speech-to-speech) |
| StepAudio Realtime | 新增 `stepaudio-3-realtime` 稳定版。国内与国际区使用不同的预设音色。支持会话默认音色和自定义 ID，工具声明嵌套在 function 中。客户端事件携带 ID，取消后丢弃未完成调用 | [国内协议](https://platform.stepfun.com/docs/zh/api-reference/realtime/chat) · [国际区音色](https://platform.stepfun.ai/docs/en/api-reference/realtime/chat) · [预览版截止日期](https://platform.stepfun.com/docs/zh/announcements/stepaudio-3-release) |

实时翻译由 OpenAI 和 Gemini 单独提供。桌面快速视觉控制依赖画面和输入回执，纯音频通话不会自动获得该权限。在手机本地设置可以为语音单独保存密钥，绑定聊天使用工具时还需要相应的聊天连接。

### 使用 Qwen3.8 Omni 双工语音

在「设置 → 供应商 → 双工语音模型」中选择「Qwen Omni Realtime」。已有业务空间连接可直接选择 `qwen3.8-omni-flash-realtime`。只有普通地域连接时，点「专用语音密钥」，选择北京或新加坡，填写该地域的百炼业务空间 ID 和对应的 API Key。ID 栏也接受该地域的 API Host 或 HTTPS 兼容模式网址。添加后测试连接并保存即可，原聊天账号保持不变。

业务空间连接的默认型号来自 `workspaceDefaultModel`。留空 ID 使用普通地域连接时，模型列表不会包含 3.8。聊天目录中的 `qwen3.8-omni-flash` 只返回文本，无法替代实时型号。实时会话的输入转写固定使用 `qwen3-asr-flash-realtime`，不受独立听写型号影响。[官方全模态模型列表](https://help.aliyun.com/zh/model-studio/omni/)

## 其他供应商调查

独立的语音服务有各自的账号和传输要求。下列入口尚未在本轮作为新的原生双工适配器交付。

| 服务 | 需要独立处理的内容 |
| --- | --- |
| [Azure OpenAI](https://learn.microsoft.com/en-us/azure/foundry/openai/how-to/realtime-audio-websockets) 与 [Vertex AI](https://docs.cloud.google.com/gemini/platform/models/guides/gemini-3-8-live) | 部署名、项目、位置或云身份，不能复用直连账号域名 |
| [Amazon Nova Sonic](https://docs.aws.amazon.com/us_en/bedrock/latest/userguide/model-card-amazon-nova-2-5-sonic.html) | Bedrock 双向事件流以及 AWS 鉴权 |
| [ElevenLabs Agents](https://elevenlabs.io/docs/eleven-agents/guides/openai-realtime-compatibility) 和 [Deepgram Voice Agent](https://developers.deepgram.com/docs/voice-agent) | 专属会话凭据、智能体配置或供应商事件流。原有转写和合成路径独立保留 |
| [豆包端到端语音](https://docs.volcengine.com/docs/doubao-voice/end-to-endreal-time-speech-large-model-api-access-document?lang=en) 和 [腾讯云实时互动](https://cloud.tencent.com/document/product/647/140327) | 应用身份、连接或房间管理及各自音频事件 |
| [Mistral Audio](https://docs.mistral.ai/studio/audio) 和 [MiniMax 流式合成](https://platform.minimax.io/docs/api-reference/speech-t2a-websocket) | 实时识别或流式合成只能证明该方向可用，无法直接声明带工具的双向会话 |

## 如何复核

```sh
npm run catalog:audit:test
node scripts/model-catalog-audit.mjs --live-public --output target/catalog-review
node --test apps/desktop/scripts/duplex-preference.test.mjs
cargo test -p nexa-core --lib live_analysis
```

结果中的 `hasDrift` 保持为真。OpenRouter 有 5 个新增但查不到可服务端点的文本 ID，另有 5 个本地 ID 未列出。部分供应商的参数、上限和重列记录也有变化。保留单独的证据和旧配置，防止根据一次公开查询覆盖用户选择。[文本核对记录](R7_TEXT_MODELS.md)解释了具体取舍。

浏览器与本地 WebSocket 测试覆盖握手、音频、事件和工具回执。账号权限、服务端实际音色、音质、计费和跨区延迟仍需相应服务的真实会话验证。设备交互的测量方法与结果见[本机配对评测](../../eval/paired/README.md)。
