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
extern "C" const void *speech_open(const char *dir, bool british, int threads) {
    const std::string d = std::string(dir) + "/";
    const std::string model = d + "model.onnx", voices = d + "voices.bin", tokens = d + "tokens.txt";
    const std::string words = d + (british ? "lexicon-gb-en.txt" : "lexicon-us-en.txt");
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
    auto a = p_SherpaOnnxOfflineTtsGenerate(static_cast<const SherpaOnnxOfflineTts *>(h), text, voice, 1.0f);
    if (!a) return 0;
    const int rate = a->sample_rate;
    sink(arg, a->samples, a->n);
    p_SherpaOnnxDestroyOfflineTtsGeneratedAudio(a);
    return rate;
}
