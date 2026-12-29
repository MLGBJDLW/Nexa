// Local diagnostic only. No capture or provider. Exercise an asynchronous
// hardware MFT directly so a software fallback cannot produce a false pass.
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <mfapi.h>
#include <mferror.h>
#include <mfidl.h>
#include <mftransform.h>
#include <wrl/client.h>
#include <cstdio>
#include <cstdlib>
#include <cstring>

using Microsoft::WRL::ComPtr;
constexpr DWORD width = 640, height = 360, fps = 30;

struct Failure { HRESULT code; int line; };
#define CHECK(call) do { const HRESULT hr_ = (call); if (FAILED(hr_)) throw Failure{hr_, __LINE__}; } while (0)

static ComPtr<IMFMediaType> video(bool encoded) {
    ComPtr<IMFMediaType> type;
    CHECK(MFCreateMediaType(&type));
    CHECK(type->SetGUID(MF_MT_MAJOR_TYPE, MFMediaType_Video));
    CHECK(type->SetGUID(MF_MT_SUBTYPE, encoded ? MFVideoFormat_H264 : MFVideoFormat_NV12));
    CHECK(MFSetAttributeSize(type.Get(), MF_MT_FRAME_SIZE, width, height));
    CHECK(MFSetAttributeRatio(type.Get(), MF_MT_FRAME_RATE, fps, 1));
    CHECK(MFSetAttributeRatio(type.Get(), MF_MT_PIXEL_ASPECT_RATIO, 1, 1));
    CHECK(type->SetUINT32(MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive));
    if (encoded) {
        CHECK(type->SetUINT32(MF_MT_AVG_BITRATE, 1200000));
        CHECK(type->SetUINT32(MF_MT_MPEG2_PROFILE, 66)); // AVC baseline
    } else {
        CHECK(type->SetUINT32(MF_MT_DEFAULT_STRIDE, width));
    }
    return type;
}

static ComPtr<IMFSample> sample(DWORD size, int index = -1) {
    ComPtr<IMFSample> s;
    ComPtr<IMFMediaBuffer> buf;
    CHECK(MFCreateSample(&s));
    CHECK(MFCreateMemoryBuffer(size, &buf));
    CHECK(s->AddBuffer(buf.Get()));
    if (index >= 0) {
        BYTE* pixels;
        CHECK(buf->Lock(&pixels, nullptr, nullptr));
        std::memset(pixels, 128, size);
        for (DWORD row = 0; row < height; ++row) {
            BYTE* line = pixels + row * width;
            std::memset(line, 32, width);
            std::memset(line + (index * 13) % (width - 64), 225, 64);
        }
        CHECK(buf->Unlock());
        CHECK(buf->SetCurrentLength(size));
        CHECK(s->SetSampleTime(index * 10000000LL / fps));
        CHECK(s->SetSampleDuration(10000000LL / fps));
    }
    return s;
}

struct Report { unsigned submitted = 0, frames = 0, bytes = 0, idrs = 0; };

static void receive(IMFTransform* encoder, Report& report) {
    MFT_OUTPUT_STREAM_INFO info{};
    CHECK(encoder->GetOutputStreamInfo(0, &info));
    MFT_OUTPUT_DATA_BUFFER out{};
    ComPtr<IMFSample> result;
    if (!(info.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES)) {
        result = sample(info.cbSize);
        out.pSample = result.Get();
    }
    DWORD status = 0;
    HRESULT hr = encoder->ProcessOutput(0, 1, &out, &status);
    if (out.pEvents) out.pEvents->Release();
    if (!result) result.Attach(out.pSample);
    CHECK(hr);
    if (!result) CHECK(E_UNEXPECTED);
    ComPtr<IMFMediaBuffer> buf;
    CHECK(result->ConvertToContiguousBuffer(&buf));
    DWORD size;
    BYTE* data;
    CHECK(buf->Lock(&data, nullptr, &size));
    // MFVideoFormat_H264 is frame aligned. Count a sample only if it
    // contains at least one Annex B coded slice, never just an SPS/PPS.
    bool slice = false, idr = false;
    for (DWORD i = 0; i + 4 < size; ++i) {
        if (data[i] || data[i + 1] || data[i + 2] != 1) continue;
        unsigned type = data[i + 3] & 31;
        slice |= type == 1 || type == 5;
        idr |= type == 5;
    }
    CHECK(buf->Unlock());
    if (!slice) CHECK(MF_E_INVALIDMEDIATYPE);
    ++report.frames;
    report.idrs += idr;
    report.bytes += size;
}

static void encode(IMFActivate* entry, unsigned count, Report& report) {
    ComPtr<IMFTransform> encoder;
    CHECK(entry->ActivateObject(IID_PPV_ARGS(&encoder)));
    ComPtr<IMFAttributes> attrs;
    CHECK(encoder->GetAttributes(&attrs));
    CHECK(attrs->SetUINT32(MF_TRANSFORM_ASYNC_UNLOCK, TRUE));
    attrs->SetUINT32(MF_LOW_LATENCY, TRUE);
    ComPtr<IMFMediaEventGenerator> events;
    CHECK(encoder.As(&events));
    CHECK(encoder->SetOutputType(0, video(true).Get(), 0));
    CHECK(encoder->SetInputType(0, video(false).Get(), 0));
    CHECK(encoder->ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0));
    CHECK(encoder->ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0));
    const auto start = GetTickCount64();
    while (GetTickCount64() - start < 8000) {
        ComPtr<IMFMediaEvent> event;
        HRESULT hr = events->GetEvent(MF_EVENT_FLAG_NO_WAIT, &event);
        if (hr == MF_E_NO_EVENTS_AVAILABLE) { Sleep(1); continue; }
        CHECK(hr);
        CHECK(event->GetStatus(&hr));
        CHECK(hr);
        MediaEventType type;
        CHECK(event->GetType(&type));
        if (type == METransformNeedInput && report.submitted < count) {
            auto input = sample(width * height * 3 / 2, report.submitted);
            CHECK(encoder->ProcessInput(0, input.Get(), 0));
            if (++report.submitted == count) {
                CHECK(encoder->ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0));
                CHECK(encoder->ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0));
            }
        } else if (type == METransformHaveOutput) {
            receive(encoder.Get(), report);
        } else if (type == METransformDrainComplete) {
            CHECK(encoder->ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0));
            if (report.frames != count || !report.idrs) CHECK(E_UNEXPECTED);
            return;
        }
    }
    CHECK(HRESULT_FROM_WIN32(ERROR_TIMEOUT));
}

int main(int argc, char** argv) {
    const unsigned count = argc == 2 ? std::atoi(argv[1]) : 0;
    if (count < 1 || count > 120 || FAILED(CoInitializeEx(nullptr, COINIT_MULTITHREADED))) return 1;
    if (FAILED(MFStartup(MF_VERSION))) { CoUninitialize(); return 1; }
    MFT_REGISTER_TYPE_INFO input{MFMediaType_Video, MFVideoFormat_NV12};
    MFT_REGISTER_TYPE_INFO output{MFMediaType_Video, MFVideoFormat_H264};
    IMFActivate** entries = nullptr;
    UINT32 length = 0;
    HRESULT hr = MFTEnumEx(MFT_CATEGORY_VIDEO_ENCODER,
        MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER,
        &input, &output, &entries, &length);
    bool done = false;
    std::printf("[");
    for (unsigned i = 0; i < length; ++i) {
        if (!done) {
            Report r;
            Failure error{S_OK, 0};
            auto start = GetTickCount64();
            try { encode(entries[i], count, r); done = true; }
            catch (Failure e) { error = e; }
            entries[i]->ShutdownObject();
            std::printf("%s{\"index\":%u,\"submitted\":%u,\"encodedFrames\":%u,"
                "\"idrFrames\":%u,\"bytes\":%u,\"elapsedMs\":%llu,"
                "\"hresult\":\"0x%08lx\",\"errorLine\":%d}",
                i ? "," : "", i, r.submitted, r.frames, r.idrs, r.bytes,
                GetTickCount64() - start, static_cast<unsigned long>(error.code), error.line);
        }
        entries[i]->Release();
    }
    std::puts("]");
    CoTaskMemFree(entries);
    MFShutdown();
    CoUninitialize();
    return FAILED(hr) ? 1 : 0;
}
