// Keep version-specific llama.cpp structs on the C++ side. Only one Rust
// worker owns the model, context and sampler. No server or command line.
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include "llama.h"
#pragma warning(disable: 4996)
#define LLAMA_FUNCS(X) \
 X(llama_backend_init) X(llama_model_default_params) X(llama_context_default_params) \
 X(llama_model_load_from_file) X(llama_model_get_vocab) X(llama_init_from_model) \
 X(llama_free) X(llama_model_free) X(llama_log_set) X(llama_memory_clear) X(llama_memory_seq_rm) X(llama_get_memory) \
 X(llama_tokenize) X(llama_token_to_piece) X(llama_vocab_is_eog) X(llama_decode) \
 X(llama_sampler_chain_init) X(llama_sampler_chain_default_params) X(llama_sampler_chain_add) \
 X(llama_sampler_init_top_k) X(llama_sampler_init_top_p) X(llama_sampler_init_temp) \
 X(llama_sampler_init_dist) X(llama_sampler_sample) X(llama_sampler_free)
#define DECL(fn) static decltype(&fn) p_##fn;
LLAMA_FUNCS(DECL)
DECL(ggml_backend_load)
DECL(ggml_backend_dev_by_type)
static llama_model * model;
static llama_context * ctx;
static llama_sampler * sampler;
static const llama_vocab * vocab;
static bool gpu;
static void quiet(ggml_log_level, const char *, void *) {}

extern "C" int engine_init(const wchar_t *dir, const char *cpu, const char *cuda) {
    if (!AddDllDirectory(dir)) return -1;
    auto lib = LoadLibraryExW(L"llama.dll", nullptr, LOAD_LIBRARY_SEARCH_USER_DIRS | LOAD_LIBRARY_SEARCH_SYSTEM32);
    auto gg = GetModuleHandleW(L"ggml.dll");
    if (!lib || !gg) return -2;
#define RESOLVE(h,fn) if (!(p_##fn = reinterpret_cast<decltype(&fn)>(GetProcAddress(h,#fn)))) return -3;
#define FROM_LLAMA(fn) RESOLVE(lib,fn)
    LLAMA_FUNCS(FROM_LLAMA)
    RESOLVE(gg,ggml_backend_load)
    RESOLVE(gg,ggml_backend_dev_by_type)
    p_llama_log_set(quiet, nullptr);
    if (!p_ggml_backend_load(cpu)) return -4;
    gpu = p_ggml_backend_load(cuda) && p_ggml_backend_dev_by_type(GGML_BACKEND_DEVICE_TYPE_GPU);
    p_llama_backend_init();
    return gpu ? 1 : 0;
}
extern "C" void engine_clear() {
    if (sampler) { p_llama_sampler_free(sampler); sampler=nullptr; }
    if (ctx) p_llama_memory_clear(p_llama_get_memory(ctx), true);
}
// Forget everything after the first `count` tokens. False if that is not possible.
extern "C" bool engine_keep(int count) {
    if (sampler) { p_llama_sampler_free(sampler); sampler=nullptr; }
    return ctx && p_llama_memory_seq_rm(p_llama_get_memory(ctx), 0, count, -1);
}
extern "C" void engine_close() {
    engine_clear();
    if (ctx) { p_llama_free(ctx); ctx=nullptr; }
    if (model) { p_llama_model_free(model); model=nullptr; }
    vocab=nullptr;
}
extern "C" int engine_open(const char *path, unsigned window, int layers) {
    engine_close();
    auto mp = p_llama_model_default_params();
    mp.n_gpu_layers = gpu ? layers : 0;
    model = p_llama_model_load_from_file(path, mp);
    if (!model) return -1;
    vocab = p_llama_model_get_vocab(model);
    auto cp = p_llama_context_default_params();
    cp.n_ctx = window;
    cp.n_batch = cp.n_ubatch = 256;
    cp.n_threads = cp.n_threads_batch = 6;
    if (gpu && layers) {
        cp.flash_attn_type = LLAMA_FLASH_ATTN_TYPE_ENABLED;
        cp.type_k = cp.type_v = GGML_TYPE_Q8_0;
    }
    ctx = p_llama_init_from_model(model, cp);
    if (!ctx) { engine_close(); return -2; }
    return 0;
}
extern "C" int engine_encode(const char *text, int len, int *tokens, int size, bool bos) {
    return p_llama_tokenize(vocab,text,len,tokens,size,bos,true);
}
extern "C" int engine_decode(int *tokens, int count) {
    llama_batch b{};
    b.n_tokens = count;
    b.token = tokens;
    return p_llama_decode(ctx,b);
}
extern "C" int engine_next(char *bytes, int cap, int *id) {
    if (!sampler) {
        sampler=p_llama_sampler_chain_init(p_llama_sampler_chain_default_params());
        p_llama_sampler_chain_add(sampler,p_llama_sampler_init_top_k(20));
        p_llama_sampler_chain_add(sampler,p_llama_sampler_init_top_p(0.92f,1));
        p_llama_sampler_chain_add(sampler,p_llama_sampler_init_temp(0.6f));
        p_llama_sampler_chain_add(sampler,p_llama_sampler_init_dist(LLAMA_DEFAULT_SEED));
    }
    *id = p_llama_sampler_sample(sampler,ctx,-1);
    if (p_llama_vocab_is_eog(vocab,*id)) return -1;
    int n=p_llama_token_to_piece(vocab,*id,bytes,cap,0,true);
    return n<0 ? -2 : n;
}
