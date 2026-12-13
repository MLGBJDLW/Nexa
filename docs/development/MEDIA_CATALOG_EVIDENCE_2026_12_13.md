# Media and decision catalog review for December 13, 2026

At 01:06 UTC the anonymous catalog audit validated 73 non-chat presets with
616 model records. The counts include regional projections, historical IDs,
local engines and watchlist entries. A record alone does not establish access.

| Operation | Presets | Records | Anonymous comparison |
| --- | ---: | ---: | --- |
| Images | 9 | 132 | [OpenRouter Images](https://openrouter.ai/api/v1/images/models) returned 67 |
| Video | 5 | 92 | [OpenRouter Videos](https://openrouter.ai/api/v1/videos/models) returned 33 |
| Embeddings | 17 | 131 | [OpenRouter Embeddings](https://openrouter.ai/api/v1/embeddings/models) returned 43 and [Jina](https://api.jina.ai/v1/models) returned 30 across operations |
| Transcription | 21 | 96 | [OpenRouter transcription](https://openrouter.ai/api/v1/models?output_modalities=transcription) returned 37 |
| Speech synthesis | 14 | 96 | [OpenRouter speech](https://openrouter.ai/api/v1/models?output_modalities=speech) returned 49 |
| Decisions | 7 | 69 | [OpenRouter Decisions](https://openrouter.ai/api/v1/models?output_modalities=decisions&endpoints=/api/alpha/decisions) returned 47 |

The seven public comparisons reported no remaining media or decision
differences. The audit skipped 57 routes without supported operation inventories
and nine credential-gated routes. The separate chat comparison can still flag
drift. The audit did not send credentials or perform paid inference.

## Deepgram streaming

The [public model inventory](https://api.deepgram.com/v1/models) lists streaming
support for the [documented Nova models](https://developers.deepgram.com/docs/models-languages-overview).
The existing Live adapter uses 16 kHz mono PCM, interim and final transcripts,
and [v1 streaming speaker labels](https://developers.deepgram.com/docs/diarization).
The catalog now exposes 14 Nova choices for this adapter.

- Nova-3 remains the default. Nova-2 and Nova-3 Medical also accept
  [multilingual recognition](https://developers.deepgram.com/docs/multilingual-code-switching).
  The supported languages vary by model.
- Nova-3 Pharma and the documented Nova-2 variants for meetings, phone calls,
  finance, conversational AI, voicemail, video, medical transcription, drive-thru,
  automotive and air traffic control use their documented English codes.
- Catalog language options govern both pickers and native validation.
  Saved meeting configurations without a model keep their original default.
  An unknown explicit model fails validation. Keys stay scoped to the selected
  service and region. Flux uses a different streaming protocol and is outside
  this adapter.

## OpenRouter Decisions

The model records for [Drex Max](https://openrouter.ai/api/v1/model/nace-ai/drex-max)
and [Drex Max Finance](https://openrouter.ai/api/v1/model/nace-ai/drex-max-finance)
give December 19, 2026 as their expiration date. Their respective
[Max](https://openrouter.ai/api/v1/models/nace-ai/drex-max/endpoints) and
[Finance](https://openrouter.ai/api/v1/models/nace-ai/drex-max-finance/endpoints)
inventories both returned DeepInfra with status 0. Both IDs remain available
as deprecated choices. The December 15 dates for Drex 1.5 and 2.0 remain
unchanged. No automatic substitution was added.

## Direct provider limits

Additional anonymous inventory requests returned HTTP 401 or 403 for OpenAI,
xAI, Google, Meta, Alibaba, both SiliconFlow regions, Zhipu, Baidu, Mistral,
Cohere, Groq, MiniMax, Runway and TypeSafe. The candidate ElevenLabs and
Voyage inventory URLs returned HTTP 404. None of those responses established
an individual model retirement. The [OpenAI](https://developers.openai.com/api/docs/deprecations)
and [Google](https://aistudio.google.com/docs/deprecations) lifecycle notices
were also reviewed. Local installations, workspace grants, custom endpoints and
provider-specific account inventories remain dependent on runtime discovery.
