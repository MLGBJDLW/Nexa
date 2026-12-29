# Image, video and embedding model review

[Development and validation](README.md) · [Catalog maintenance](MODEL_CATALOG_MAINTENANCE.md)

Reviewed on December 29, 2026 against Nexa `75ae84c0e`. The three catalogs cover 31 route and region entries with 373 model records, including retained IDs and disabled contracts. Counts below distinguish public inventories from the IDs saved in Nexa. An ID in a public catalog does not establish account access. This review made no paid inference, generation or private-account requests.

## Images

[Nine routes, 136 stored records](../../shared/image-provider-presets.json)

| Route | Stored | Evidence and decision |
| --- | ---: | --- |
| OpenAI | 13 | [Retirements](https://developers.openai.com/api/docs/deprecations) confirm February 10, 2027 for GPT Image 2 and its April snapshot. Preserve the 2.6 Flare default, both successor choices and the retired 1.x records. No automatic substitution. |
| xAI | 4 | The [release notes](https://docs.grok.com/developers/release-notes) document the Quality and Pro aliases now served by the 2.0 model with low quality. Keep both original IDs. The [request guide](https://docs.x.ai/developers/model-capabilities/images/generation) permits 1k and 2k. A 1.5K pricing row alone does not establish a request value. |
| Google Gemini | 6 | The [retirement table](https://ai.google.dev/gemini-api/docs/deprecations) recommends Nano Banana 3 for 3.1 Flash Image and 3.1 Flash Lite Image for 2.5 Flash Image. The latter shuts down March 15, 2027. The [changelog](https://ai.google.dev/gemini-api/docs/changelog) marks 3.1 Flash Image deprecated without a cutoff. Updated successor hints, keeping the selected model and the 2.1 default. |
| Alibaba mainland China | 15 | [DashScope contract](https://help.aliyun.com/zh/model-studio/qwen-image-generation-and-editing-api-reference) confirms ordered image inputs followed by one text prompt. Qwen Image 2.1 accepts up to ten and 3.0 up to three, including any edit guide. The normal file scope, disclosure approval and raster checks stay in force. |
| Alibaba international | 15 | [International contract](https://www.alibabacloud.com/help/en/model-studio/qwen-image-generation-and-editing-api-reference) confirms the same shape and synchronous data URLs. Preserve regional credentials, explicit preview restrictions and the text-only constraint on unrelated adapters. |
| Zhipu | 2 | [GLM Image](https://docs.bigmodel.cn/cn/guide/models/image-generation/glm-image) now has local validation for 1000 prompt characters and 512–2048 pixel edges in steps of 32. [CogView 4](https://docs.bigmodel.cn/cn/guide/models/image-generation/cogview-4) retains its own controls. |
| OpenRouter | 79 | The [public image list](https://openrouter.ai/api/v1/images/models) returned 68 IDs, all covered. The [3.1 Flash Image Preview](https://openrouter.ai/google/gemini-3.1-flash-image-preview) and [3 Pro Image Preview](https://openrouter.ai/google/gemini-3-pro-image-preview) pages both date the lack of providers to December 28, 2026. Both exact image endpoint lookups also returned 404. These two IDs join nine earlier unserved records. Keep saved IDs visible, prevent new calls and never redirect to a different route. |
| Custom Images API | 0 | User-configured route. No publisher inventory. Preserve explicit base URL, model and credential scope. |
| Meta | 2 | [Muse Image 2](https://dev.meta.ai/docs/muse-image) accepts exact pixel sizes. Validate aspect ratio and area after rounding the two edges independently. Added HD, Full HD and square options only for 2.0. The earlier model interprets sizes differently and its built-in external search has distinct disclosure implications. Its existing generation-only route remains unchanged. |

## Video

[Five routes, 102 stored records](../../shared/video-provider-presets.json)

| Route | Stored | Evidence and decision |
| --- | ---: | --- |
| MiniMax H3 | 7 | The [V2 API](https://platform.minimax.io/docs/api-reference/video-generation-v2-create) and [pricing table](https://platform.minimax.io/docs/pricing/overview) now include 1080P for Max and Max Turbo. Enabled 5–15 seconds for all four supported operations. USD per second for output and reference video are respectively 0.16 / 0.143 and 0.08 / 0.12. Other models keep their original resolution sets. |
| MiniMax Hailuo | 8 | The [V1 generation API](https://platform.minimax.io/docs/api-reference/video-generation-t2v) remains distinct. H3 rates, reference limits and parameters do not apply. No new V1 route was verified. |
| Runway | 37 | Compared [OpenAPI](https://docs.dev.runwayml.com/openapi.json) text, image and video inputs, with 35, 35 and 21 operation records respectively. Their union matches all 37 stored IDs. The [December 21 changes](https://docs.dev.runwayml.com/changelog/) add up to five video and five MP3/WAV references to Muse Video 2. Each video must be at least four seconds. Their total cannot exceed 30 seconds. Cost remains eight credits per output second. Updated the [contract fixture](../../crates/core/src/media_generation/adapters/fixtures/runway-video-contracts.json) with the public source digest and field constraints. |
| ByteDance direct | 7 | The [Ark model list](https://docs.volcengine.com/docs/ark/model-list?lang=zh) and [creation API](https://docs.volcengine.com/docs/ark/create-video-generation-task-api?lang=zh) cover the Beijing versions of Seedance 2.6, 2.6 Flash, 2.5, 2.5 Flash, 2.0, 2.0 Fast and 2.0 Mini. Use the selected Ark key for creation and [status](https://docs.volcengine.com/docs/ark/get-video-generation-task-api?lang=zh), and download the signed MP4 without a bearer token. |
| OpenRouter | 43 | [Video inventory](https://openrouter.ai/api/v1/videos/models) returned 37 IDs. All 37 have selectable operations. Six retired records preserve prior settings. The [request schema](https://github.com/OpenRouterTeam/python-sdk/blob/main/src/openrouter/components/videogenerationrequest.py) permits omission of duration and resolution where the input determines them. |

#### Source media and request controls

For [FLUX Video Edit](https://openrouter.ai/black-forest-labs/flux-video-edit),
use one source video up to 15 seconds and 50 MiB. Only this OpenRouter edit
route receives `task=edit`. [Aleph 2](https://openrouter.ai/runway/aleph-2)
accepts a prompt and a source video. [FLUX Upscale V2](https://openrouter.ai/black-forest-labs/flux-video-upscale)
uses the [upscale factor and creativity](https://docs.eu.bfl.ai/flux_tools/flux_video_upscale)
on clips up to 60 seconds and 30 fps. [Avatar IV](https://openrouter.ai/heygen/avatar-iv)
needs a photo and an audio track for the supported mode. [Avatar 6](https://openrouter.ai/heygen/heygen-avatar-6)
and [Turbo](https://openrouter.ai/heygen/heygen-avatar-6-turbo) accept a photo,
a video or both with one audio track. A motion prompt cannot replace that track.

All seven Ark models accept text, a first frame, a first and last frame or
reference media. Explicit edits and extensions use the 2.5 and 2.6 contracts.
Edits inherit the verified clip length and set `duration=-1` on the wire.
The [delete operation](https://docs.volcengine.com/docs/ark/cancel-or-delete-video-generation-tasks-api?lang=zh)
can remove terminal records, so Nexa leaves it disabled. The provider bills
tokens. Nexa leaves the monetary estimate unknown.

## Embeddings

[Seventeen routes, 135 stored records](../../shared/embedding-provider-presets.json)

The settings editor now checks the same dimension constraints as the Rust client, including aliases, inherited manual values and provider-specific sets. Incompatible dimensions can be corrected explicitly before testing, saving or rebuilding. No vector space or selected account changes automatically.

| Route | Stored | Evidence and decision |
| --- | ---: | --- |
| OpenAI | 3 | [Embedding guide](https://developers.openai.com/api/docs/guides/embeddings) confirms the 3-series defaults and optional shortening. Added input limits, keeping the Ada record. |
| Alibaba mainland China | 6 | [Mainland contract](https://help.aliyun.com/zh/model-studio/embedding-interfaces-compatible-with-openai) confirms Qwen 3.7 standard and Flash use distinct dimension sets, with up to 20 texts per call. |
| Alibaba Singapore | 3 | [Regional API](https://www.alibabacloud.com/help/en/model-studio/embedding-interfaces-compatible-with-openai) checked separately. No mainland Flash projection. Preserve the existing compatible route and workspace-specific overrides. |
| Alibaba Hong Kong | 1 | [Regional API](https://www.alibabacloud.com/help/en/model-studio/embedding-interfaces-compatible-with-openai) lists v4. Kept the region isolated. |
| Jina | 18 | [Public inventory](https://api.jina.ai/v1/models) returned 32 records spanning several operations. The 18 dense text-capable entries including CLIP are covered. [Omni 5.1](https://jina.ai/models/jina-embeddings-v5.1-omni-small) supports retrieval tasks. Other operations remain separate. |
| Mistral | 2 | [Mistral Embed](https://docs.mistral.ai/models/mistral-embed-23-12) and [Codestral Embed](https://docs.mistral.ai/models/codestral-embed-25-05) retain distinct dimension handling. The [Clipstral weights](https://docs.mistral.ai/models/mistral-multimodal-embed) alone do not verify a hosted text-embedding ID. |
| SiliconFlow China | 8 | [Domestic API](https://docs.siliconflow.cn/docs/api/embeddings-post) includes 1536 and 2560 for the larger Qwen3 models. Preserved the existing defaults. |
| SiliconFlow international | 3 | [International API](https://docs.siliconflow.com/en/api-reference/embeddings/create-embeddings) lists a narrower set. Updated model evidence and added a test rejecting the mainland-only setting on the international route. |
| Zhipu | 2 | [Embedding-3](https://docs.bigmodel.cn/cn/guide/models/embedding/embedding-3) and [Embedding-2](https://docs.bigmodel.cn/cn/guide/models/embedding/embedding-2) specify different per-item limits. Kept 3072 and 512 respectively, with the latter's 8K batch bound. |
| Baidu Qianfan | 4 | [Qianfan v2](https://cloud.baidu.com/doc/qianfan-api/s/qmwbl45cf) confirms 384 tokens for Embedding-V1, 512 for BGE and single-item requests for Tao. |
| Voyage | 22 | [Current embedding models](https://docs.voyageai.com/docs/embeddings) include Voyage 4, Large, Lite and Code 4. Kept saved legacy and deprecated models distinct. |
| Cohere | 7 | [Cohere limits](https://docs.cohere.com/docs/cohere-embed) and [V2 requests](https://docs.cohere.com/reference/embed) confirm version-specific shapes. Added effective input limits for all four 512-token v3 models to prevent oversized index chunks. V4 and V5 retain their separate dimension sets. |
| Google Gemini | 2 | [Google's schedule](https://ai.google.dev/gemini-api/docs/deprecations) confirms May 14, 2028 for embedding-001. Added an embedding-2 successor hint without reusing existing vectors. |
| OpenRouter | 46 | [Public inventory](https://openrouter.ai/api/v1/embeddings/models) returned 42 IDs without another page. Three retired entries and [one free NVIDIA route](https://openrouter.ai/nvidia/nemotron-3.5-embed-1b:free) were absent. Keep the latter unselected and require an account check before relying on availability. |
| Ollama | 8 | [Local embedding guide](https://docs.ollama.com/capabilities/embeddings) and [Qwen3 tags](https://ollama.com/library/qwen3-embedding) checked. An installation's local model tags remain authoritative. |
| LM Studio | 0 | [Compatibility API](https://lmstudio.ai/docs/developer/openai-compat) supports embeddings and [model listing](https://lmstudio.ai/docs/developer/openai-compat/models). No assumption about loaded models. |
| Custom embeddings | 0 | User-configured compatible service. No publisher inventory. The endpoint-specific test remains necessary. |

## Reproduction

```sh
node --test apps/desktop/scripts/media-provider-refresh.test.mjs apps/desktop/scripts/provider-picker.test.mjs apps/desktop/scripts/provider-operations.test.mjs scripts/runway-november17-contracts.test.mjs
npm --prefix apps/desktop run test:image-provider-catalog
cargo test -p nexa-core --lib image_generation_tool
cargo test -p nexa-core --lib h3_variants_use_v2
cargo test -p nexa-core --lib muse_video_2
cargo test -p nexa-core --lib media_generation::adapters::ark
cargo test -p nexa-core --lib media_generation::adapters::openrouter
```

The model lists and public schemas can change independently of a release. Repeat public-list comparisons before marking a route retired. Preserve existing credentials and prevent any fallback from sending inputs to another account.
