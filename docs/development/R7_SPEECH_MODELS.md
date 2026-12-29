# 语音识别与合成供应商复核

本轮以 2026-12-29 的 Nexa 工作区为基线。[识别目录](../../shared/stt-provider-presets.json)含 23 个预设和 119 条模型记录，[合成目录](../../shared/tts-provider-presets.json)含 16 个预设和 565 条记录。同一供应商的文件、流式、区域和语音模型路由分别计数。识别目录保留 4 个已下线 ID，供已有配置给出明确错误。Deepgram 将音色与语言放入模型 ID，Flux 的 356 个选择和 Aura 的 104 个选择分别绑定各自的协议版本。

表中 **A** 表示官方接口结构或官方在线模型目录与本地请求、解析或目录回归均已核对。**B** 表示检查了厂商文档或项目源码，保留现有适配范围。**C** 表示公开清单间存在差异，或可用性取决于私有部署。没有用个人密钥执行付费请求。这里的证据不能推断账户权限、时延或音质。仅返回转写的实时识别与可以生成回复音频的双工会话分开配置。

## 识别

| 预设 | 记录数 | 证据 | 核对结果与一手来源 |
|---|---:|:---:|---|
| local-whisper | 1 | B | 保留本地转写默认值 `whisper-local`，实际权重由视频与音频设置决定。[Candle Whisper](https://github.com/huggingface/candle/blob/main/candle-examples/examples/whisper/main.rs) |
| openai | 7 | A | 新配置使用 `gpt-transcribe`。保留旧快照及其独立退役日期，不能把所有旧 ID 统一标成已下线。[文件转写](https://developers.openai.com/api/docs/guides/speech-to-text) · [退役清单](https://developers.openai.com/api/docs/deprecations) |
| openai-live | 3 | B | 保留 `gpt-live-transcribe` 和客户端提交，兼容 `gpt-transcribe` 与旧兼容路由。[实时转写](https://developers.openai.com/api/docs/guides/realtime-transcription) |
| openrouter | 42 | A/C | 专用目录 40 条，综合目录 45 条。4 个 Mistral `:batch` 仅属于批处理。剩余差异为 `fish-audio/transcribe-2-pro:free`，综合目录有一个端点，专用清单缺失，保留手动选择。另保留已移除的 MAI 1.5 标识。[专用清单](https://openrouter.ai/api/v1/audio/transcriptions/models) · [综合清单](https://openrouter.ai/api/v1/models?output_modalities=transcription) · [批处理契约](https://www.openrouter.ai/docs/batch-quickstart) |
| groq | 2 | B | Whisper Large v3 与 Turbo 均有正式接口，默认 Turbo。[Groq 语音识别](https://console.groq.com/docs/speech-to-text) |
| alibaba-qwen-audio-streaming | 6 | B | 连续麦克风默认 3.1 ASR Flash Streaming。短语音 Message、Fun-ASR 和 Paraformer 保持各自的结束及区域条件。[实时识别指南](https://help.aliyun.com/en/model-studio/real-time-speech-recognition-user-guide) · [短语音](https://help.aliyun.com/en/model-studio/qwen-audio-3-1-asr-flash-message) |
| alibaba-qwen-audio | 3 | B | 保留 Qwen Audio 3.1 Flash 文件转写及 3.0 兼容项。[模型清单](https://docs.modelstudio.console.alibabacloud.com/en/model-studio/asr-model) |
| alibaba-qwen-asr | 2 | B | 保留 Qwen3-ASR-Flash 通用 ID，已退役的日期快照只在官方路由禁用。[识别产品说明](https://docs.modelstudio.console.alibabacloud.com/en/model-studio/asr-model) |
| alibaba-qwen-realtime | 2 | B | 保留 Qwen3-ASR-Flash-Realtime 及其快照的生命周期，不把旧 WebSocket 迁到新的文件路由。[实时识别](https://help.aliyun.com/en/model-studio/real-time-speech-recognition-user-guide) |
| siliconflow | 8 | B/C | 中文站接口示例仅列部分 ID。结合官方公告保留 XingChenASR 3.2 和已下线的 GSR 1.0 标记，Xing-Audio 4.0 保持预览。[中国站接口](https://docs.siliconflow.cn/docs/api/audio-transcriptions-post) · [更新公告](https://docs.siliconflow.cn/docs/release-notes/overview) |
| siliconflow-international | 2 | B | 国际站单独维护 SenseVoiceSmall 与 TeleSpeechASR，未把中国站专有部署投射到该站。[国际站接口](https://docs.siliconflow.com/en/api-reference/audio/create-audio-transcriptions) |
| sherpa-sense-voice | 1 | B | 本地 SenseVoice 路线按可执行文件和模型文件检查。[SenseVoice](https://k2-fsa.github.io/sherpa/onnx/sense-voice/index.html) |
| sherpa-zipformer | 1 | B | 编码器、解码器和 joiner 必须齐备。[离线 Transducer](https://k2-fsa.github.io/sherpa/onnx/pretrained_models/offline-transducer/index.html) |
| custom-openai | 1 | C | `whisper-1` 仅作为兼容示例。私有网关自行决定部署 ID，不继承公有云退役判断。[参考协议](https://developers.openai.com/api/docs/guides/speech-to-text) |
| google-transcribe | 2 | A | 新配置选 `gemini-transcribe-1`，原 3.5 选择按原 ID 发送。[官方升级说明](https://aistudio.google.com/docs/changelog) · [文件转写](https://aistudio.google.com/docs/transcribe) |
| google-transcribe-live | 2 | A | 新配置选 `gemini-transcribe-live-1`，保留 3.5 Live 的单独回归和客户端结束语义。[Live Transcribe](https://aistudio.google.com/docs/live-api/live-transcribe) |
| elevenlabs-scribe | 2 | A | 新增 Scribe v3 及 v2 直连。通过 `xi-api-key` 和 multipart 的 `file`、`model_id` 请求转写。v3 为额外语言逐个重复 `secondary_language_codes`。只读原始 `text`，不触发付费编辑。未把 Scribe Live 或专门的医疗流程并入普通文件转写。[接口](https://elevenlabs.io/docs/api-reference/speech-to-text/convert) · [多语种参数](https://elevenlabs.io/docs/eleven-api/guides/how-to/speech-to-text/batch/number-and-language-options) |
| meta-transcribe | 1 | A | 保留 `muse-voice-transcribe-1.0` 和 `request` 与 `audio` 两段式请求。[Meta Muse](https://dev.meta.ai/docs/api-reference/voice/transcribe) |
| tencent-realtime | 3 | A | 补入 `16k_zh_en_meeting_speaker`。与 Speaker 2.0 一样启用说话人分离，未开启跨会话声纹上下文。普通 2.0 保持无分离。[腾讯云 ASR V2，12 月 24 日更新](https://cloud.tencent.com/document/product/1093/131127) |
| deepgram-realtime | 14 | A/C | [公开目录](https://api.deepgram.com/v1/models)按流式能力与型号去重后有 15 条 Nova 2/3 记录。14 条与预设相符。2023 年版本的 `nova-2-ea` 缺少当前[型号与语言说明](https://developers.deepgram.com/docs/models-languages-overview)，保留为待核验项。 |
| deepgram-flux | 6 | B | 识别使用 `/v2/listen`，默认明确指定 `flux-general-multi-v1.5`。无版本别名可能仍指向 v1.0。[版本公告](https://developers.deepgram.com/changelog/2026/12/17) |
| mistral | 5 | A | 文件默认调整为 Voxtral Mini Transcribe 3.1，保留 3.0、Small 和 2602 的独立 ID 与旧别名。[Mini 3.1](https://docs.mistral.ai/models/voxtral-mini-transcribe-3-1) · [Small 3.1](https://docs.mistral.ai/models/voxtral-small-transcribe-3-1) |
| mistral-realtime | 3 | A | 实时识别默认调整为 Mini Transcribe Realtime 3.1。3.0 仍支持原生说话人分离。[实时模型](https://docs.mistral.ai/models/voxtral-mini-transcribe-realtime-3-1) |

## 合成

| 预设 | 记录数 | 证据 | 核对结果与一手来源 |
|---|---:|:---:|---|
| openai | 5 | A | 旧 Speech 模型计划于 2027-01-06 关闭。新建配置不自动选择已弃用型号。迁移目标 `gpt-realtime-2.1-mini` 需要不同的会话协议，不能填入 `/v1/audio/speech`。[Speech 迁移说明](https://developers.openai.com/api/docs/guides/text-to-speech) |
| openrouter | 56 | A | 56 个模型 ID 与在线清单一致。Fish S1、MAI Voice 2 及其 Flash 版本标记 2026-12-31 到期。保留现有播放格式约束与 PCM 转 WAV 的专用处理。[合成模型接口](https://openrouter.ai/api/v1/audio/speech/models) · [生命周期目录](https://openrouter.ai/api/v1/models?output_modalities=speech) |
| groq | 2 | B | Orpheus 英语与沙特阿拉伯语分开选声，保留 200 字符限制。[Orpheus](https://console.groq.com/docs/text-to-speech/orpheus) |
| deepgram-flux-tts | 356 | A | 新增 `POST /v2/speak`，使用 `Token` 鉴权、完整音色模型 ID 和 MP3。每次最多 2,000 字符。厂商表中 42 个语言后缀，239 个常规 ID、117 个抢先体验 ID。中文等抢先体验语言宜用文字写出数字与日期。默认 `flux-sienna-en`，中文可试 `flux-bo-zh`。[REST 接口](https://developers.deepgram.com/reference/speak/v-2/audio/generate) · [音色表](https://developers.deepgram.com/docs/flux-tts/voices) |
| deepgram-aura-tts | 104 | A/C | [公开目录](https://api.deepgram.com/v1/models)列出 104 个 Aura 和 Aura-2 音色。其中 102 个同时出现在[厂商音色表](https://developers.deepgram.com/docs/tts-models)和 [OpenAPI 源码](https://github.com/deepgram/deepgram-api-specs/blob/main/openapi.yml)。`aura-2-leon-es` 和 `aura-2-valentina-es` 只出现在目录，需手动选择并验证账号。与 Flux 复用 MP3 播放与分段，使用 [v1/speak](https://developers.deepgram.com/docs/text-to-speech) 和 2,000 字符上限。 |
| elevenlabs | 9 | B | 保留 Flash v2.5 低延迟默认、v4 对话及 v4 Turbo 等专用适配，旧 Turbo v2 仅兼容已有配置。[模型生命周期](https://elevenlabs.io/docs/overview/models) · [对话接口](https://elevenlabs.io/docs/api-reference/text-to-dialogue/convert) |
| azure-speech | 1 | B | `neural` 是服务配置，地区与具体声音由端点和账户音色列表决定。[Azure REST](https://learn.microsoft.com/en-us/azure/ai-services/speech-service/rest-text-to-speech) |
| minimax | 8 | B | 保留 Speech 2.8 Turbo 和 HD，2.6 及更早的 ID 留作兼容。[MiniMax 同步语音](https://platform.minimax.io/docs/api-reference/speech-t2a-http) |
| qwen-audio-generation | 1 | B | 3.1 TTS Next 使用生成式描述，单独保留无音色 ID 的输入。[模型说明](https://help.aliyun.com/zh/model-studio/qwen-audio-3-1-tts-next) |
| dashscope-cosyvoice | 8 | A | 补齐 Qwen Audio 3.1 Flash 在北京和新加坡共有的 84 个音色，Plus 保持 4 个。另 69 个 Flash 北京专属音色不加入跨区静态列表。保留 CosyVoice 模型的独立绑定和账户发现。[Qwen 音色表](https://www.alibabacloud.com/help/en/model-studio/qwen-audio-tts-voice-list) · [CosyVoice](https://www.alibabacloud.com/help/en/model-studio/cosyvoice-voice-list) |
| sherpa-onnx | 3 | B | VITS、Kokoro、Kitten 由本地文件与工具版本决定。[Sherpa 合成模型](https://k2-fsa.github.io/sherpa/onnx/tts/index.html) |
| siliconflow | 2 | B | 中国站维持 MOSS 与 CosyVoice2 的模型专属音色。[中国站语音合成](https://docs.siliconflow.cn/docs/api/audio-speech-post) |
| siliconflow-international | 3 | B/C | 国际站保留 CosyVoice2、Fish Speech 和 IndexTTS-2。不同文档的列举范围不一致，未据此删除原有选择。[国际站接口](https://docs.siliconflow.com/en/api-reference/audio/create-speech) · [使用说明](https://docs.siliconflow.com/en/userguide/capabilities/text-to-speech) |
| google-gemini | 2 | A | 保留 3.8 Flash 和 Flash-Lite，补齐 30 个内置音色，默认 Kore。账户的私有及扩展音色不写入公共目录。[Gemini Speech](https://aistudio.google.com/docs/speech-generation) |
| mistral | 3 | A | 新配置默认 Mini TTS 3.1。3.0 与 3.1 共用 43 个当前预设音色，另保留 Jane 兼容项。[3.1 模型](https://docs.mistral.ai/models/voxtral-mini-tts-3-1) · [音色表](https://docs.mistral.ai/studio/audio/text-to-speech/voices) |
| mistral-realtime | 2 | A | 同步 43 个音色和 3.1 推荐值，仍通过专用 WebSocket 合成再交给播放器。[实时合成](https://docs.mistral.ai/studio/audio/text-to-speech/speak-in-realtime) |

## 复验

在仓库根目录运行 `node --test apps/desktop/scripts/speech-provider-presets.test.mjs`，检查新建默认值、旧 ID、语种、音色、播放上限和端点隔离。运行以下用例核对 HTTP 请求、响应和腾讯引擎参数。回环使用本机模拟应答，仅验证协议。

```sh
cargo test -p nexa-core --lib native_file_asr_contracts
cargo test -p nexa-core --lib deepgram_flux_speech
cargo test -p nexa-core --lib signs_the_exact_v2_request
cargo test -p nexa-core --lib tts_provider_catalog
```

### 在手机上复验

1. 打开手机设置中的语音，分别将识别和朗读切换至自配服务。选择 ElevenLabs Scribe 与 Deepgram Flux TTS，确认前者显示 `scribe_v3`，后者显示 `flux-sienna-en`。Flux 的型号已包含音色和语言，无需填写第二个音色字段。腾讯实时转写的入口在会议转写与说话人设置中。
2. 在双工语音模型中选择 StepAudio Realtime 或 Grok Voice。添加独立语音密钥并保存后，重新启动应用，检查所选账户和模型。删除该账户后须重新选择。普通文本会话仍使用自己的模型连接。详见[双工接口复核](R7_DUPLEX_MODELS.zh-CN.md)。
3. 在 `apps/desktop` 下运行 `npx playwright test e2e/mobile-settings-tabs.spec.ts`。测试用临时值模拟凭据，并检查传入测试连接的参数和本地偏好均无密钥。真实应用中按下测试连接会访问所选服务。

此前的临时 Android 模拟器实测覆盖双工账户的新增、保存、重启恢复和删除。本轮在 360 像素宽的 Chromium 测试页面中从 Flux 切换至 Aura，确认地址变为 v1、显示 104 项、默认选用 `aura-2-thalia-en` 且清空旧密钥。没有连接真实付费账户，未测生产服务的音质、地区可用性和计费。
