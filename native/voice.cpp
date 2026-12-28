// Natural speech from the Kokoro voice model, through sherpa-onnx. Loaded on
// first use so the app starts without it. One Rust thread owns each handle.
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <string>
#pragma warning(disable: 4996)
#include "sherpa-c-api.h"
#define FUNCS(X) X(SherpaOnnxCreateOfflineTts) X(SherpaOnnxDestroyOfflineTts) \
 X(SherpaOnnxOfflineTtsGenerate) X(SherpaOnnxDestroyOfflineTtsGeneratedAudio)
#define DECL(fn) static decltype(&fn) p_##fn;
FUNCS(DECL)

extern "C" bool speech_init(const wchar_t *dir) {
    // Windows has its own onnxruntime.dll, so load ours first and by full path.
    std::wstring base(dir);
    const DWORD flags = LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32;
    if (!LoadLibraryExW((base + L"\\onnxruntime.dll").c_str(), nullptr, flags)) return false;
    auto lib = LoadLibraryExW((base + L"\\sherpa-onnx-c-api.dll").c_str(), nullptr, flags);
    if (!lib) return false;
#define RESOLVE(fn) if (!(p_##fn = reinterpret_cast<decltype(&fn)>(GetProcAddress(lib,#fn)))) return false;
    FUNCS(RESOLVE)
    return true;
}
// `more` is a second word list, for what the voice's own one lacks. It may be empty.
extern "C" const void *speech_open(const char *dir, const char *more, bool british, int threads) {
    const std::string d = std::string(dir) + "/";
    const std::string model = d + "model.onnx", voices = d + "voices.bin", tokens = d + "tokens.txt";
    const std::string words = d + (british ? "lexicon-gb-en.txt" : "lexicon-us-en.txt") + (*more ? "," : "") + more;
    SherpaOnnxOfflineTtsConfig c{};
    auto &k = c.model.kokoro;
    k.model = model.c_str();
    k.voices = voices.c_str();
    k.tokens = tokens.c_str();
    k.lexicon = words.c_str();
    k.length_scale = 1.0f;
    c.model.num_threads = threads;
    c.model.provider = "cpu";
    c.max_num_sentences = 1;
    c.silence_scale = 0.2f;
    return p_SherpaOnnxCreateOfflineTts(&c);
}
extern "C" void speech_close(const void *h) {
    p_SherpaOnnxDestroyOfflineTts(static_cast<const SherpaOnnxOfflineTts *>(h));
}
// Speak text and hand the samples to the sink. Returns the sample rate, or 0.
extern "C" int speech_make(const void *h, const char *text, int voice, void (*sink)(void *, const float *, int), void *arg) {
    auto a = p_SherpaOnnxOfflineTtsGenerate(static_cast<const SherpaOnnxOfflineTts *>(h), text, voice, 1.06f);
    if (!a) return 0;
    const int rate = a->sample_rate;
    sink(arg, a->samples, a->n);
    p_SherpaOnnxDestroyOfflineTtsGeneratedAudio(a);
    return rate;
}

// The default microphone as 16 kHz mono, with what the speakers are playing
// taken out by Windows' own echo canceller. One thread owns each handle.
#include <mmsystem.h>
#include <mmreg.h>
#include <objbase.h>
#include <dmo.h>
#include <mediaobj.h>
#include <uuids.h>
#include <propsys.h>
#include <wmcodecdsp.h>
#include <wrl/client.h>
#pragma comment(lib, "wmcodecdspuuid")
#pragma comment(lib, "dmoguids")
#pragma comment(lib, "strmiids")
#pragma comment(lib, "msdmo")
#pragma comment(lib, "ole32")
#pragma comment(lib, "winmm")
namespace {
struct Buffer final : IMediaBuffer {
    BYTE data[32000]{};
    DWORD used = 0;
    STDMETHODIMP QueryInterface(REFIID id, void **out) override {
        if (id != __uuidof(IUnknown) && id != __uuidof(IMediaBuffer)) { *out = nullptr; return E_NOINTERFACE; }
        *out = static_cast<IMediaBuffer *>(this);
        return S_OK;
    }
    // Lives inside Ear, which outlives every user of it.
    STDMETHODIMP_(ULONG) AddRef() override { return 1; }
    STDMETHODIMP_(ULONG) Release() override { return 1; }
    STDMETHODIMP SetLength(DWORD n) override { used = n; return S_OK; }
    STDMETHODIMP GetMaxLength(DWORD *n) override { *n = sizeof data; return S_OK; }
    STDMETHODIMP GetBufferAndLength(BYTE **p, DWORD *n) override { if (p) *p = data; if (n) *n = used; return S_OK; }
};
// The canceller only delivers while the speakers run, so silence loops on them.
struct Hum {
    HWAVEOUT out = nullptr;
    short data[16000]{};
    WAVEHDR head{};
    void start(const WAVEFORMATEX &f) {
        if (waveOutOpen(&out, WAVE_MAPPER, &f, 0, 0, CALLBACK_NULL)) { out = nullptr; return; }
        head.lpData = reinterpret_cast<char *>(data);
        head.dwBufferLength = sizeof data;
        waveOutPrepareHeader(out, &head, sizeof head);
        head.dwFlags |= WHDR_BEGINLOOP | WHDR_ENDLOOP;
        head.dwLoops = 0xFFFFFFFF;
        waveOutWrite(out, &head, sizeof head);
    }
    ~Hum() {
        if (!out) return;
        waveOutReset(out);
        waveOutUnprepareHeader(out, &head, sizeof head);
        waveOutClose(out);
    }
};
struct Ear { Microsoft::WRL::ComPtr<IMediaObject> dmo; Buffer buffer; Hum hum; };
}
extern "C" void ear_close(void *h) {
    auto e = static_cast<Ear *>(h);
    e->dmo->FreeStreamingResources();
    SecureZeroMemory(e->buffer.data, sizeof e->buffer.data);
    delete e;
}
extern "C" void *ear_open() {
    static thread_local HRESULT com = CoInitializeEx(nullptr, COINIT_MULTITHREADED);
    (void)com;
    auto e = new Ear;
    Microsoft::WRL::ComPtr<IPropertyStore> props;
    PROPVARIANT v{};
    v.vt = VT_I4;
    v.lVal = SINGLE_CHANNEL_AEC;
    WAVEFORMATEX f{WAVE_FORMAT_PCM, 1, 16000, 32000, 2, 16, 0};
    DMO_MEDIA_TYPE t{};
    t.majortype = MEDIATYPE_Audio;
    t.subtype = MEDIASUBTYPE_PCM;
    t.bFixedSizeSamples = TRUE;
    t.lSampleSize = 2;
    t.formattype = FORMAT_WaveFormatEx;
    t.cbFormat = sizeof f;
    t.pbFormat = reinterpret_cast<BYTE *>(&f);
    if (SUCCEEDED(CoCreateInstance(CLSID_CWMAudioAEC, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&e->dmo)))
        && SUCCEEDED(e->dmo.As(&props)) && SUCCEEDED(props->SetValue(MFPKEY_WMAAECMA_SYSTEM_MODE, v))
        && SUCCEEDED(e->dmo->SetOutputType(0, &t, 0)) && SUCCEEDED(e->dmo->AllocateStreamingResources())) {
        e->hum.start(f);
        return e;
    }
    e->dmo.Reset();
    delete e;
    return nullptr;
}
// Hands over what was recorded since the last call. False if the device is gone.
extern "C" bool ear_read(void *h, void (*sink)(void *, const short *, int), void *arg) {
    auto e = static_cast<Ear *>(h);
    DMO_OUTPUT_DATA_BUFFER out{};
    do {
        e->buffer.used = 0;
        out.pBuffer = &e->buffer;
        out.dwStatus = 0;
        DWORD status = 0;
        const HRESULT hr = e->dmo->ProcessOutput(0, 1, &out, &status);
        if (FAILED(hr)) return false;
        if (hr == S_FALSE || !e->buffer.used) break;
        sink(arg, reinterpret_cast<short *>(e->buffer.data), static_cast<int>(e->buffer.used / 2));
    } while (out.dwStatus & DMO_OUTPUT_DATA_BUFFERF_INCOMPLETE);
    return true;
}
