// Optional local Mandarin streaming recognizer. Runs out of process so its
// ONNX Runtime version does not constrain the desktop's OCR/embedding stack.
// stdin: little-endian epoch, sample count, PCM16. A zero count seals a turn.
// stdout: epoch TAB hypothesis or epoch TAB final TAB complete text.
// No network, audio files, logging of transcripts, or desktop access.
#include <fcntl.h>
#ifdef _WIN32
#include <io.h>
#endif
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "sherpa-onnx/c-api/c-api.h"

int main(int argc, char **argv) {
    const int rate = argc == 2 ? atoi(argv[1]) : 0;
    if (rate != 16000 && rate != 24000) return 1;
#ifdef _WIN32
    _setmode(_fileno(stdin), _O_BINARY);
    _setmode(_fileno(stdout), _O_BINARY);
#endif
    SherpaOnnxOnlineRecognizerConfig cfg = {0};
    cfg.feat_config.sample_rate = 16000;
    cfg.feat_config.feature_dim = 80;
    cfg.model_config.transducer.encoder = "encoder.onnx";
    cfg.model_config.transducer.decoder = "decoder.onnx";
    cfg.model_config.transducer.joiner = "joiner.onnx";
    cfg.model_config.tokens = "tokens.txt";
    cfg.model_config.provider = "cpu";
    cfg.model_config.num_threads = 2;
    cfg.decoding_method = "modified_beam_search";
    cfg.max_active_paths = 4;
    cfg.model_config.modeling_unit = "cjkchar";
    cfg.hotwords_buf = "小助手\n打开\n点击\n改成\n改点\n停下\n停止\n等于几\n等于多少\n星期几\n";
    cfg.hotwords_buf_size = (int)strlen(cfg.hotwords_buf);
    cfg.hotwords_score = 1.55f;
    const SherpaOnnxOnlineRecognizer *r = SherpaOnnxCreateOnlineRecognizer(&cfg);
    if (!r) return 2;
    const SherpaOnnxOnlineStream *s = NULL;
    uint32_t current = 0, header[2];
    int16_t samples[16384];
    float wave[16384];
    char last[4096] = {0};
    puts("ready\tfinal-v1");
    fflush(stdout);
    while (fread(header, sizeof(header), 1, stdin) == 1) {
        const uint32_t n = header[1];
        if (n > 16384 || fread(samples, 2, n, stdin) != n) break;
        if (n == 0) {
            if (!s || current != header[0]) continue;
            // The streaming model needs right context. It stays entirely
            // inside this worker and is never sent to the audio transport.
            const float tail[12000] = {0};
            SherpaOnnxOnlineStreamAcceptWaveform(s, rate, tail, rate / 2);
            SherpaOnnxOnlineStreamInputFinished(s);
            while (SherpaOnnxIsOnlineStreamReady(r, s)) SherpaOnnxDecodeOnlineStream(r, s);
            const SherpaOnnxOnlineRecognizerResult *res = SherpaOnnxGetOnlineStreamResult(r, s);
            const char *text = res && res->text ? res->text : "";
            if (strlen(text) < sizeof(last) && !strpbrk(text, "\t\n\r")) {
                printf("%u\tfinal\t%s\n", current, text);
                fflush(stdout);
            }
            if (res) SherpaOnnxDestroyOnlineRecognizerResult(res);
            SherpaOnnxDestroyOnlineStream(s);
            s = NULL;
            continue;
        }
        if (current != header[0] || !s) {
            if (s) SherpaOnnxDestroyOnlineStream(s);
            s = SherpaOnnxCreateOnlineStream(r);
            if (!s) break;
            // Populate the feature extractor's left context immediately.
            // This is private decoder state and adds no capture or playout delay.
            const float history[5280] = {0};
            SherpaOnnxOnlineStreamAcceptWaveform(s, rate, history, rate * 220 / 1000);
            current = header[0];
            last[0] = '\0';
        }
        for (uint32_t i = 0; i < n; ++i) wave[i] = samples[i] / 32768.f;
        SherpaOnnxOnlineStreamAcceptWaveform(s, rate, wave, n);
        while (SherpaOnnxIsOnlineStreamReady(r, s)) {
            SherpaOnnxDecodeOnlineStream(r, s);
            const SherpaOnnxOnlineRecognizerResult *res = SherpaOnnxGetOnlineStreamResult(r, s);
            if (!res) break;
            if (res->text && *res->text && strlen(res->text) < sizeof(last) &&
                strcmp(res->text, last) && !strpbrk(res->text, "\t\n\r")) {
                strcpy(last, res->text);
                printf("%u\t%s\n", current, last);
                fflush(stdout);
            }
            SherpaOnnxDestroyOnlineRecognizerResult(res);
        }
    }
    if (s) SherpaOnnxDestroyOnlineStream(s);
    SherpaOnnxDestroyOnlineRecognizer(r);
    return 0;
}
