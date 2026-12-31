// Seeing and operating the Windows desktop for Freebird: screenshots, the
// accessibility tree, mouse and keyboard input, and a click-through marker.
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <windows.h>
#include <windowsx.h>
#include <objbase.h>
#include <shellapi.h>
#include <shlobj.h>
#include <uiautomation.h>
#include <wincodec.h>
#include <wrl/client.h>
#include <algorithm>
#include <cmath>
#include <atomic>
#include <cwctype>
#include <string>
#include <thread>
#include <vector>
#include <mutex>
namespace Gdiplus { using std::min; using std::max; }
#include <gdiplus.h>
#pragma comment(lib, "gdiplus")
#pragma comment(lib, "ole32")
#pragma comment(lib, "oleaut32")
#pragma comment(lib, "uuid")
#pragma comment(lib, "windowscodecs")
#pragma comment(lib, "gdi32")
#pragma comment(lib, "user32")
#pragma comment(lib, "shell32")
using Microsoft::WRL::ComPtr;

namespace {
constexpr ULONG_PTR OURS = 0x454D414E; // tags input this file sends
constexpr UINT WATCH = WM_APP + 1, DRAW = WM_APP + 2, UNDRAW = WM_APP + 3;
// Something shown to the user. `until` is 0 for a card that waits for them.
struct Shape { int kind, x, y, tx, ty; ULONGLONG until; DWORD color; std::wstring text; };
std::atomic<DWORD> service{0};
std::atomic<ULONGLONG> user_at{0};
std::atomic<bool> panic{false};
POINT rest{};
void (*on_hotkey)() = nullptr;
std::vector<Shape> shapes;

void com() { static thread_local HRESULT hr = CoInitializeEx(nullptr, COINIT_MULTITHREADED); (void)hr; }
bool own(HWND w) {
    DWORD pid = 0;
    if (w) GetWindowThreadProcessId(w, &pid);
    return pid == GetCurrentProcessId();
}
LRESULT CALLBACK mouse_hook(int code, WPARAM w, LPARAM l) {
    if (code == HC_ACTION) {
        auto &m = *reinterpret_cast<MSLLHOOKSTRUCT *>(l);
        // Small jitters of a resting mouse are not the user taking over.
        bool moved = abs(m.pt.x - rest.x) + abs(m.pt.y - rest.y) > 14;
        if (m.dwExtraInfo == OURS) rest = m.pt;
        else if (w != WM_MOUSEMOVE || moved) {
            rest = m.pt;
            if (!own(GetAncestor(WindowFromPoint(m.pt), GA_ROOT))) user_at = GetTickCount64();
        }
    }
    return CallNextHookEx(nullptr, code, w, l);
}
LRESULT CALLBACK key_hook(int code, WPARAM w, LPARAM l) {
    if (code == HC_ACTION && (w == WM_KEYDOWN || w == WM_SYSKEYDOWN)) {
        auto &k = *reinterpret_cast<KBDLLHOOKSTRUCT *>(l);
        if (k.dwExtraInfo != OURS) {
            // Only the time is kept, never which key, apart from Escape twice.
            static ULONGLONG escape = 0;
            const auto now = GetTickCount64();
            if (k.vkCode == VK_ESCAPE) {
                if (now - escape < 1000) panic = true;
                escape = now;
            }
            if (!own(GetForegroundWindow())) user_at = now;
        }
    }
    return CallNextHookEx(nullptr, code, w, l);
}
// Draw every shape into one window just large enough, with smooth edges.
void render(HWND h) {
    using namespace Gdiplus;
    const auto now = GetTickCount64();
    shapes.erase(std::remove_if(shapes.begin(), shapes.end(), [&](auto &s) { return s.until && s.until <= now; }), shapes.end());
    if (shapes.empty()) { KillTimer(h, 1); ShowWindow(h, SW_HIDE); return; }
    MONITORINFO mi{sizeof mi};
    GetMonitorInfoW(MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY), &mi);
    const float z = GetDpiForSystem() / 96.f;
    Bitmap probe(1, 1, PixelFormat32bppPARGB);
    Graphics ruler(&probe);
    FontFamily family(L"Segoe UI");
    Font label(&family, 17 * z, FontStyleBold, UnitPixel), body(&family, 16 * z, FontStyleRegular, UnitPixel), head(&family, 12 * z, FontStyleBold, UnitPixel);
    struct Placed { RectF text, all; };
    std::vector<Placed> placed;
    RectF whole;
    for (auto &s : shapes) {
        Placed p;
        const bool card = s.kind >= 3;
        if (!s.text.empty()) ruler.MeasureString(s.text.c_str(), -1, card ? &body : &label, RectF(0, 0, (card ? 490 : 420) * z, 2000), &p.text);
        if (card) {
            const float w = std::max(p.text.Width, 240 * z) + 36 * z, t = p.text.Height + 48 * z;
            p.all = RectF((mi.rcWork.left + mi.rcWork.right - w) / 2, mi.rcWork.top + 108 * z, w, t);
        } else {
            const int r = s.kind == 0 ? s.tx : 0;
            const float l = static_cast<float>(std::min(s.x, r ? s.x - r : s.tx)), t = static_cast<float>(std::min(s.y, r ? s.y - r : s.ty));
            const float e = static_cast<float>(std::max(s.x, r ? s.x + r : s.tx)), b = static_cast<float>(std::max(s.y, r ? s.y + r : s.ty));
            // The label goes under a circle or box, and at the tail of an arrow.
            p.text.Width += 16 * z;
            p.text.Height += 8 * z;
            const bool up = s.kind == 1 ? s.ty > s.y : b + p.text.Height + 14 > mi.rcMonitor.bottom;
            p.text.X = s.kind == 1 ? s.x - p.text.Width / 2 : (l + e - p.text.Width) / 2;
            p.text.Y = s.kind == 1 ? (up ? s.y - p.text.Height - 6 : s.y + 6.f) : (up ? t - p.text.Height - 10 : b + 10);
            p.text.X = std::clamp(p.text.X, static_cast<float>(mi.rcMonitor.left), std::max<float>(static_cast<float>(mi.rcMonitor.left), mi.rcMonitor.right - p.text.Width));
            p.all = RectF(l, t, e - l, b - t);
            p.all.Inflate(26 * z, 26 * z);
            if (!s.text.empty()) RectF::Union(p.all, p.all, p.text);
        }
        if (placed.empty()) whole = p.all; else RectF::Union(whole, whole, p.all);
        placed.push_back(p);
    }
    const int left = static_cast<int>(std::floor(whole.X)), top = static_cast<int>(std::floor(whole.Y));
    const int w = static_cast<int>(whole.Width) + 3, t = static_cast<int>(whole.Height) + 3;
    HDC screen = GetDC(nullptr), dc = CreateCompatibleDC(screen);
    BITMAPINFO bi{};
    bi.bmiHeader = {sizeof(BITMAPINFOHEADER), w, -t, 1, 32, BI_RGB};
    void *bits = nullptr;
    HBITMAP bmp = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &bits, nullptr, 0);
    if (bmp) {
        auto old = SelectObject(dc, bmp);
        {
            Bitmap canvas(w, t, w * 4, PixelFormat32bppPARGB, static_cast<BYTE *>(bits));
            Graphics g(&canvas);
            g.SetSmoothingMode(SmoothingModeAntiAlias);
            g.SetTextRenderingHint(TextRenderingHintAntiAliasGridFit);
            g.TranslateTransform(static_cast<float>(-left), static_cast<float>(-top));
            for (size_t i = 0; i < shapes.size(); i++) {
                auto &s = shapes[i];
                auto &p = placed[i];
                const Color color(255, GetBValue(s.color), GetGValue(s.color), GetRValue(s.color));
                SolidBrush ink(color), dark(Color(255, 12, 12, 15)), page(Color(245, 18, 18, 22)), white(Color(255, 244, 242, 238));
                Pen halo(Color(150, 0, 0, 0), 9 * z), pen(color, 5 * z);
                if (s.kind >= 3) {
                    const bool light = (s.color & 0x01000000u) != 0;
                    const float d = 32 * z;
                    auto &r = p.all;
                    GraphicsPath tile;
                    tile.AddArc(r.X, r.Y, d, d, 180.f, 90.f);
                    tile.AddArc(r.GetRight()-d, r.Y, d, d, 270.f, 90.f);
                    tile.AddArc(r.GetRight()-d, r.GetBottom()-d, d, d, 0.f, 90.f);
                    tile.AddArc(r.X, r.GetBottom()-d, d, d, 90.f, 90.f);
                    tile.CloseFigure();
                    SolidBrush glass(light ? Color(248,250,249,254) : Color(246,27,25,35));
                    SolidBrush purple(light ? Color(255,93,46,174) : Color(255,200,165,255));
                    Pen edge(light ? Color(145,153,133,184) : Color(132,123,105,150), z);
                    g.FillPath(&glass, &tile);
                    g.DrawPath(&edge, &tile);
                    g.FillEllipse(&purple, r.X+17*z, r.Y+16*z, 6*z, 6*z);
                    g.DrawString(s.kind==4 ? L"Freebird asks" : L"Freebird", -1, &head,
                        PointF(r.X+28*z,r.Y+11*z), &purple);
                    g.DrawString(s.text.c_str(), -1, &body, RectF(r.X+15*z, r.Y+33*z,
                        r.Width-28*z, p.text.Height+4*z), nullptr, light ? &dark : &white);
                    continue;
                }
                for (Pen *line : {&halo, &pen}) {
                    if (s.kind == 0) g.DrawEllipse(line, s.x - s.tx, s.y - s.tx, 2 * s.tx, 2 * s.tx);
                    else if (s.kind == 2) g.DrawRectangle(line, std::min(s.x, s.tx), std::min(s.y, s.ty), abs(s.tx - s.x), abs(s.ty - s.y));
                    else {
                        const float dx = static_cast<float>(s.tx - s.x), dy = static_cast<float>(s.ty - s.y), n = std::max(1.f, std::hypot(dx, dy));
                        const float ux = dx / n, uy = dy / n, k = std::min(24 * z, n);
                        line->SetStartCap(LineCapRound);
                        line->SetEndCap(LineCapRound);
                        line->SetLineJoin(LineJoinRound);
                        g.DrawLine(line, s.x, s.y, s.tx, s.ty);
                        const PointF tip[3] = {{s.tx - k * (ux - uy * .6f), s.ty - k * (uy + ux * .6f)}, {static_cast<float>(s.tx), static_cast<float>(s.ty)}, {s.tx - k * (ux + uy * .6f), s.ty - k * (uy - ux * .6f)}};
                        g.DrawLines(line, tip, 3);
                    }
                }
                if (!s.text.empty()) {
                    g.FillRectangle(&ink, p.text);
                    g.DrawString(s.text.c_str(), -1, &label, RectF(p.text.X + 8 * z, p.text.Y + 4 * z, p.text.Width, p.text.Height), nullptr, &dark);
                }
            }
        }
        POINT at{left, top}, from{0, 0};
        SIZE size{w, t};
        BLENDFUNCTION blend{AC_SRC_OVER, 0, 255, AC_SRC_ALPHA};
        SetWindowPos(h, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW);
        UpdateLayeredWindow(h, screen, &at, &size, dc, &from, 0, &blend, ULW_ALPHA);
        SelectObject(dc, old);
        DeleteObject(bmp);
    }
    DeleteDC(dc);
    ReleaseDC(nullptr, screen);
    SetTimer(h, 1, 100, nullptr);
}
LRESULT CALLBACK draw_proc(HWND h, UINT m, WPARAM w, LPARAM l) {
    if (m == WM_TIMER) {
        const auto now = GetTickCount64();
        for (auto &s : shapes) if (s.until && s.until <= now) { render(h); break; }
        return 0;
    }
    return DefWindowProcW(h, m, w, l);
}
void serve(HANDLE ready) {
    WNDCLASSW wc{};
    wc.lpfnWndProc = draw_proc;
    wc.hInstance = GetModuleHandleW(nullptr);
    wc.lpszClassName = L"EmancipatedOverlay";
    RegisterClassW(&wc);
    Gdiplus::GdiplusStartupInput start;
    ULONG_PTR token = 0;
    Gdiplus::GdiplusStartup(&token, &start, nullptr);
    HWND ring = CreateWindowExW(WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
        wc.lpszClassName, L"", WS_POPUP, 0, 0, 10, 10, nullptr, nullptr, wc.hInstance, nullptr);
    SetWindowDisplayAffinity(ring, WDA_EXCLUDEFROMCAPTURE);
    MSG msg;
    PeekMessageW(&msg, nullptr, 0, 0, PM_NOREMOVE);
    if (on_hotkey) RegisterHotKey(nullptr, 1, MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT, VK_SPACE);
    service = GetCurrentThreadId();
    SetEvent(ready);
    HHOOK mouse = nullptr, keys = nullptr;
    while (GetMessageW(&msg, nullptr, 0, 0) > 0) {
        if (msg.hwnd == nullptr && msg.message == WM_HOTKEY) on_hotkey();
        else if (msg.hwnd == nullptr && msg.message == WATCH) {
            if (msg.wParam && !mouse) {
                GetCursorPos(&rest);
                mouse = SetWindowsHookExW(WH_MOUSE_LL, mouse_hook, wc.hInstance, 0);
                keys = SetWindowsHookExW(WH_KEYBOARD_LL, key_hook, wc.hInstance, 0);
            } else if (!msg.wParam && mouse) {
                UnhookWindowsHookEx(mouse);
                UnhookWindowsHookEx(keys);
                mouse = keys = nullptr;
            }
        } else if (msg.hwnd == nullptr && msg.message == DRAW) {
            auto s = reinterpret_cast<Shape *>(msg.lParam);
            // There is room for one card at a time.
            if (s->kind >= 3) shapes.erase(std::remove_if(shapes.begin(), shapes.end(), [](auto &o) { return o.kind >= 3; }), shapes.end());
            if (shapes.size() < 40) shapes.push_back(*s);
            delete s;
            render(ring);
        } else if (msg.hwnd == nullptr && msg.message == UNDRAW) {
            shapes.clear();
            render(ring);
        } else { TranslateMessage(&msg); DispatchMessageW(&msg); }
    }
}
void mouse_event_at(std::vector<INPUT> &in, int x, int y, DWORD flags, DWORD data = 0) {
    INPUT i{};
    i.type = INPUT_MOUSE;
    const int l = GetSystemMetrics(SM_XVIRTUALSCREEN), t = GetSystemMetrics(SM_YVIRTUALSCREEN);
    const int w = GetSystemMetrics(SM_CXVIRTUALSCREEN), h = GetSystemMetrics(SM_CYVIRTUALSCREEN);
    i.mi.dx = static_cast<LONG>(((x - l) * 65536LL + 32768) / w);
    i.mi.dy = static_cast<LONG>(((y - t) * 65536LL + 32768) / h);
    i.mi.dwFlags = flags | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK | MOUSEEVENTF_MOVE;
    i.mi.mouseData = data;
    i.mi.dwExtraInfo = OURS;
    in.push_back(i);
}
// This app's bar floats above other windows. Slide it sideways off the place to
// click, so it stays at its edge of the screen.
void dodge(int x, int y) {
    HWND w = GetAncestor(WindowFromPoint({x, y}), GA_ROOT);
    if (!w || !own(w)) return;
    RECT r;
    MONITORINFO mi{sizeof mi};
    GetWindowRect(w, &r);
    GetMonitorInfoW(MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST), &mi);
    const int left = x - 24 - (r.right - r.left);
    SetWindowPos(w, nullptr, left >= mi.rcWork.left ? left : x + 24, r.top,
        0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
}
INPUT key(WORD vk, bool up) {
    INPUT i{};
    i.type = INPUT_KEYBOARD;
    i.ki.wVk = vk;
    i.ki.wScan = static_cast<WORD>(MapVirtualKeyW(vk, MAPVK_VK_TO_VSC));
    const bool extended = (vk >= VK_PRIOR && vk <= VK_DOWN) || vk == VK_INSERT || vk == VK_DELETE || vk == VK_LWIN;
    i.ki.dwFlags = (up ? KEYEVENTF_KEYUP : 0) | (extended ? KEYEVENTF_EXTENDEDKEY : 0);
    i.ki.dwExtraInfo = OURS;
    return i;
}
bool send(std::vector<INPUT> &in) {
    return SendInput(static_cast<UINT>(in.size()), in.data(), sizeof(INPUT)) == in.size();
}
bool shown(HWND w) {
    BOOL cloaked = FALSE;
    static auto get = reinterpret_cast<HRESULT(WINAPI *)(HWND, DWORD, PVOID, DWORD)>(
        GetProcAddress(LoadLibraryExW(L"dwmapi.dll", nullptr, LOAD_LIBRARY_SEARCH_SYSTEM32), "DwmGetWindowAttribute"));
    if (get) get(w, 14 /* DWMWA_CLOAKED */, &cloaked, sizeof cloaked);
    return IsWindowVisible(w) && !cloaked && GetWindowTextLengthW(w) > 0 && !(GetWindowLongW(w, GWL_EXSTYLE) & WS_EX_TOOLWINDOW);
}
std::vector<HWND> windows() {
    std::vector<HWND> out;
    EnumWindows([](HWND w, LPARAM p) -> BOOL {
        if (shown(w) && !own(w)) reinterpret_cast<std::vector<HWND> *>(p)->push_back(w);
        return TRUE;
    }, reinterpret_cast<LPARAM>(&out));
    return out;
}
std::wstring title(HWND w) {
    wchar_t s[300]{};
    GetWindowTextW(w, s, 300);
    return s;
}
std::wstring lower(std::wstring s) {
    for (auto &c : s) c = static_cast<wchar_t>(std::towlower(c));
    return s;
}
bool raise(HWND w) {
    if (IsIconic(w)) ShowWindow(w, SW_RESTORE);
    if (GetForegroundWindow() == w) return true;
    if (!SetForegroundWindow(w)) {
        // Windows lets a process that just sent input change the foreground.
        std::vector<INPUT> in{key(VK_MENU, false), key(VK_MENU, true)};
        send(in);
        SetForegroundWindow(w);
    }
    for (int i = 0; i < 20 && GetForegroundWindow() != w; i++) Sleep(10);
    return GetForegroundWindow() == w;
}
ComPtr<IUIAutomation> automation() {
    com();
    static thread_local ComPtr<IUIAutomation> uia;
    if (!uia) {
        ComPtr<IUIAutomation2> two;
        if (SUCCEEDED(CoCreateInstance(CLSID_CUIAutomation8, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&two)))) {
            // An unresponsive app must not hang the agent.
            two->put_ConnectionTimeout(1000);
            two->put_TransactionTimeout(2500);
            two.As(&uia);
        }
    }
    return uia;
}
std::wstring text(HRESULT (STDMETHODCALLTYPE IUIAutomationElement::*get)(BSTR *), IUIAutomationElement *e) {
    BSTR b = nullptr;
    std::wstring s;
    if (SUCCEEDED((e->*get)(&b)) && b) s = b;
    SysFreeString(b);
    return s;
}
const wchar_t *kind(CONTROLTYPEID t) {
    switch (t) {
    case UIA_ButtonControlTypeId: return L"button";
    case UIA_CheckBoxControlTypeId: return L"checkbox";
    case UIA_ComboBoxControlTypeId: return L"combobox";
    case UIA_EditControlTypeId: return L"edit";
    case UIA_HyperlinkControlTypeId: return L"link";
    case UIA_ListItemControlTypeId: return L"item";
    case UIA_MenuItemControlTypeId: return L"menuitem";
    case UIA_RadioButtonControlTypeId: return L"radio";
    case UIA_SliderControlTypeId: return L"slider";
    case UIA_TabItemControlTypeId: return L"tab";
    case UIA_TreeItemControlTypeId: return L"treeitem";
    case UIA_SplitButtonControlTypeId: return L"button";
    case UIA_DocumentControlTypeId: return L"document";
    case UIA_DataItemControlTypeId: return L"row";
    case UIA_TextControlTypeId: return L"text";
    default: return nullptr;
    }
}
}

using Bytes = void (*)(void *, const unsigned char *, int);
using Element = void (*)(void *, const int *box, const wchar_t *kind, const wchar_t *name, const wchar_t *value);
using Text = void (*)(void *, const wchar_t *);

// Starts the hotkey, input watching and marker thread. Safe to call again.
extern "C" void desk_start(void (*hotkey)()) {
    static std::atomic<bool> begun{false};
    if (begun.exchange(true)) return;
    on_hotkey = hotkey;
    // Real pixels everywhere. The app has already asked for this; the CLI has not.
    SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    HANDLE ready = CreateEventW(nullptr, TRUE, FALSE, nullptr);
    std::thread(serve, ready).detach();
    WaitForSingleObject(ready, 2000);
    CloseHandle(ready);
}
extern "C" void desk_watch(bool on) {
    panic = false;
    user_at = 0;
    PostThreadMessageW(service, WATCH, on, 0);
}
extern "C" bool desk_panic() { return panic; }
// Milliseconds since the user last touched the mouse or keyboard elsewhere.
extern "C" unsigned long long desk_idle() { return GetTickCount64() - user_at; }

// JPEG of the monitor with the active window. `box` gets its place on the
// desktop, then the size of the image.
extern "C" bool desk_shot(int most, int box[6], Bytes sink, void *arg) {
    com();
    MONITORINFO mi{sizeof mi};
    GetMonitorInfoW(MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY), &mi);
    const RECT r = mi.rcMonitor;
    const int w = r.right - r.left, h = r.bottom - r.top, side = std::max(w, h);
    const int iw = side > most ? w * most / side : w, ih = side > most ? h * most / side : h;
    const int out[6] = {r.left, r.top, w, h, iw, ih};
    std::copy(out, out + 6, box);
    HDC screen = GetDC(nullptr), dc = CreateCompatibleDC(screen);
    BITMAPINFO bi{};
    bi.bmiHeader = {sizeof(BITMAPINFOHEADER), iw, -ih, 1, 24, BI_RGB};
    void *bits = nullptr;
    HBITMAP bmp = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &bits, nullptr, 0);
    auto old = SelectObject(dc, bmp);
    SetStretchBltMode(dc, HALFTONE);
    bool ok = StretchBlt(dc, 0, 0, iw, ih, screen, r.left, r.top, w, h, SRCCOPY | CAPTUREBLT);
    GdiFlush();
    const UINT stride = (iw * 3 + 3) & ~3u;
    ComPtr<IWICImagingFactory> wic;
    ComPtr<IStream> stream;
    ComPtr<IWICBitmapEncoder> enc;
    ComPtr<IWICBitmapFrameEncode> frame;
    ComPtr<IPropertyBag2> props;
    WICPixelFormatGUID format = GUID_WICPixelFormat24bppBGR;
    auto good = [&](HRESULT hr) { return ok = ok && SUCCEEDED(hr); };
    if (good(CoCreateInstance(CLSID_WICImagingFactory, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&wic)))
        && good(CreateStreamOnHGlobal(nullptr, TRUE, &stream)) && good(wic->CreateEncoder(GUID_ContainerFormatJpeg, nullptr, &enc))
        && good(enc->Initialize(stream.Get(), WICBitmapEncoderNoCache)) && good(enc->CreateNewFrame(&frame, &props))) {
        PROPBAG2 opt{};
        opt.pstrName = const_cast<wchar_t *>(L"ImageQuality");
        VARIANT v;
        VariantInit(&v);
        v.vt = VT_R4;
        v.fltVal = 0.8f;
        props->Write(1, &opt, &v);
        if (good(frame->Initialize(props.Get())) && good(frame->SetSize(iw, ih)) && good(frame->SetPixelFormat(&format))
            && good(frame->WritePixels(ih, stride, stride * ih, static_cast<BYTE *>(bits))) && good(frame->Commit()) && good(enc->Commit())) {
            HGLOBAL mem = nullptr;
            STATSTG st{};
            GetHGlobalFromStream(stream.Get(), &mem);
            stream->Stat(&st, STATFLAG_NONAME);
            sink(arg, static_cast<unsigned char *>(GlobalLock(mem)), static_cast<int>(st.cbSize.QuadPart));
            GlobalUnlock(mem);
        }
    }
    SelectObject(dc, old);
    DeleteObject(bmp);
    DeleteDC(dc);
    ReleaseDC(nullptr, screen);
    return ok;
}
// A tiny grey picture of the whole desktop, to notice when it stops changing.
extern "C" void desk_thumb(unsigned char out[160 * 90 * 4]) {
    HDC screen = GetDC(nullptr), dc = CreateCompatibleDC(screen);
    BITMAPINFO bi{};
    bi.bmiHeader = {sizeof(BITMAPINFOHEADER), 160, -90, 1, 32, BI_RGB};
    void *bits = nullptr;
    HBITMAP bmp = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &bits, nullptr, 0);
    auto old = SelectObject(dc, bmp);
    SetStretchBltMode(dc, COLORONCOLOR);
    StretchBlt(dc, 0, 0, 160, 90, screen, GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN),
        GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN), SRCCOPY);
    GdiFlush();
    memcpy(out, bits, 160 * 90 * 4);
    SelectObject(dc, old);
    DeleteObject(bmp);
    DeleteDC(dc);
    ReleaseDC(nullptr, screen);
}
// The visible controls of the active window and any open menu.
extern "C" void desk_tree(int limit, Element sink, void *arg) {
    auto uia = automation();
    if (!uia) return;
    ComPtr<IUIAutomationCacheRequest> cache;
    uia->CreateCacheRequest(&cache);
    for (auto p : {UIA_NamePropertyId, UIA_ControlTypePropertyId, UIA_BoundingRectanglePropertyId, UIA_ValueValuePropertyId})
        cache->AddProperty(p);
    ComPtr<IUIAutomationCondition> shown, content, both;
    VARIANT no;
    VariantInit(&no);
    no.vt = VT_BOOL;
    no.boolVal = VARIANT_FALSE;
    uia->CreatePropertyCondition(UIA_IsOffscreenPropertyId, no, &shown);
    uia->get_ControlViewCondition(&content);
    uia->CreateAndCondition(shown.Get(), content.Get(), &both);
    HWND roots[2] = {FindWindowW(L"#32768", nullptr), GetForegroundWindow()};
    int n = 0;
    for (HWND root : roots) {
        if (!root || !IsWindowVisible(root)) continue;
        RECT area;
        GetWindowRect(root, &area);
        ComPtr<IUIAutomationElement> top;
        ComPtr<IUIAutomationElementArray> all;
        if (FAILED(uia->ElementFromHandle(root, &top)) || !top
            || FAILED(top->FindAllBuildCache(TreeScope_Descendants, both.Get(), cache.Get(), &all)) || !all) continue;
        int count = 0;
        all->get_Length(&count);
        for (int i = 0; i < count && n < limit; i++) {
            ComPtr<IUIAutomationElement> e;
            CONTROLTYPEID type = 0;
            RECT r{}, seen;
            if (FAILED(all->GetElement(i, &e)) || FAILED(e->get_CachedControlType(&type))) continue;
            const wchar_t *k = kind(type);
            if (!k || FAILED(e->get_CachedBoundingRectangle(&r)) || !IntersectRect(&seen, &r, &area)) continue;
            auto name = text(&IUIAutomationElement::get_CachedName, e.Get());
            VARIANT v;
            VariantInit(&v);
            std::wstring value;
            if (SUCCEEDED(e->GetCachedPropertyValue(UIA_ValueValuePropertyId, &v)) && v.vt == VT_BSTR && v.bstrVal) value = v.bstrVal;
            VariantClear(&v);
            if (name.empty() && value.empty() && type != UIA_EditControlTypeId && type != UIA_DocumentControlTypeId) continue;
            const int box[4] = {seen.left, seen.top, seen.right, seen.bottom};
            sink(arg, box, k, name.c_str(), value.c_str());
            n++;
        }
    }
}
// What is under a point, in words: its own name and that of its parent.
extern "C" void desk_name(int x, int y, Text sink, void *arg) {
    auto uia = automation();
    if (!uia) return;
    ComPtr<IUIAutomationElement> e, up;
    ComPtr<IUIAutomationTreeWalker> walk;
    dodge(x, y);
    if (FAILED(uia->ElementFromPoint({x, y}, &e)) || !e) return;
    auto name = text(&IUIAutomationElement::get_CurrentName, e.Get());
    CONTROLTYPEID type = 0;
    e->get_CurrentControlType(&type);
    // Icons and labels sit inside the button that does the work.
    if (type != UIA_ButtonControlTypeId && SUCCEEDED(uia->get_ControlViewWalker(&walk)) && SUCCEEDED(walk->GetParentElement(e.Get(), &up)) && up) {
        up->get_CurrentControlType(&type);
        if (type == UIA_ButtonControlTypeId || type == UIA_SplitButtonControlTypeId || type == UIA_MenuItemControlTypeId || type == UIA_HyperlinkControlTypeId) {
            auto outer = text(&IUIAutomationElement::get_CurrentName, up.Get());
            if (outer != name) name += L" " + outer;
        }
    }
    sink(arg, name.c_str());
}
extern "C" bool desk_click(int x, int y, int button, int count) {
    const DWORD down[3] = {MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_MIDDLEDOWN};
    std::vector<INPUT> in;
    dodge(x, y);
    mouse_event_at(in, x, y, 0);
    bool ok = send(in);
    if (count == 0) return ok; // hover
    Sleep(12); // lets the app notice the hover first
    in.clear();
    for (int i = 0; i < count; i++) {
        mouse_event_at(in, x, y, down[button]);
        mouse_event_at(in, x, y, down[button] << 1);
    }
    return ok && send(in);
}
extern "C" bool desk_drag(int x, int y, int tx, int ty) {
    std::vector<INPUT> in;
    dodge(x, y);
    dodge(tx, ty);
    mouse_event_at(in, x, y, 0);
    mouse_event_at(in, x, y, MOUSEEVENTF_LEFTDOWN);
    bool ok = send(in);
    for (int i = 1; i <= 12; i++) {
        Sleep(12);
        in.clear();
        mouse_event_at(in, x + (tx - x) * i / 12, y + (ty - y) * i / 12, 0);
        ok = send(in) && ok;
    }
    Sleep(40);
    in.clear();
    mouse_event_at(in, tx, ty, MOUSEEVENTF_LEFTUP);
    return send(in) && ok;
}
extern "C" bool desk_scroll(int x, int y, int notches) {
    std::vector<INPUT> in;
    dodge(x, y);
    mouse_event_at(in, x, y, 0);
    mouse_event_at(in, x, y, MOUSEEVENTF_WHEEL, static_cast<DWORD>(notches * WHEEL_DELTA));
    return send(in);
}
// Keys the user still holds, such as those of the shortcut that opened the bar,
// would turn letters into commands.
void let_go(std::vector<INPUT> &in) {
    for (WORD vk : {VK_LSHIFT, VK_RSHIFT, VK_LCONTROL, VK_RCONTROL, VK_LMENU, VK_RMENU, VK_LWIN, VK_RWIN})
        if (GetAsyncKeyState(vk) & 0x8000) in.push_back(key(vk, true));
}
// Keys go down in order and come up in reverse.
extern "C" bool desk_keys(const unsigned short *vk, int n) {
    std::vector<INPUT> in;
    let_go(in);
    for (int i = 0; i < n; i++) in.push_back(key(vk[i], false));
    for (int i = n; i-- > 0;) in.push_back(key(vk[i], true));
    return send(in);
}
namespace {
// A window that lends the clipboard one text and notices when it is read.
struct Lender { std::wstring text; ULONGLONG read = 0; };
HGLOBAL copy(const void *p, size_t n) {
    HGLOBAL h = GlobalAlloc(GMEM_MOVEABLE, n);
    if (h) {
        memcpy(GlobalLock(h), p, n);
        GlobalUnlock(h);
    }
    return h;
}
LRESULT CALLBACK lend_proc(HWND h, UINT m, WPARAM w, LPARAM l) {
    if (m == WM_RENDERFORMAT && w == CF_UNICODETEXT) {
        auto &it = *reinterpret_cast<Lender *>(GetWindowLongPtrW(h, GWLP_USERDATA));
        SetClipboardData(CF_UNICODETEXT, copy(it.text.c_str(), (it.text.size() + 1) * sizeof(wchar_t)));
        it.read = GetTickCount64();
        return 0;
    }
    return DefWindowProcW(h, m, w, l);
}
bool open_clipboard(HWND h) {
    for (int i = 0; i < 25; i++) {
        if (OpenClipboard(h)) return true;
        Sleep(8);
    }
    return false;
}
// Paste, then give the user their clipboard back. False if nothing read it.
bool paste(const std::wstring &s) {
    static const wchar_t *cls = [] {
        WNDCLASSW wc{};
        wc.lpfnWndProc = lend_proc;
        wc.hInstance = GetModuleHandleW(nullptr);
        wc.lpszClassName = L"EmancipatedClipboard";
        RegisterClassW(&wc);
        return wc.lpszClassName;
    }();
    HWND h = CreateWindowExW(0, cls, L"", 0, 0, 0, 0, 0, HWND_MESSAGE, nullptr, GetModuleHandleW(nullptr), nullptr);
    if (!h) return false;
    Lender it{s};
    SetWindowLongPtrW(h, GWLP_USERDATA, reinterpret_cast<LONG_PTR>(&it));
    if (!open_clipboard(h)) { DestroyWindow(h); return false; }
    std::vector<std::pair<UINT, HGLOBAL>> old;
    for (UINT f = EnumClipboardFormats(0); f; f = EnumClipboardFormats(f)) {
        // These are handles to drawings, not memory. Windows remakes a bitmap
        // from the copy of its data that comes with it.
        if (f == CF_BITMAP || f == CF_PALETTE || f == CF_METAFILEPICT || f == CF_ENHMETAFILE || f == CF_OWNERDISPLAY
            || (f >= CF_DSPTEXT && f <= CF_DSPENHMETAFILE) || (f >= CF_PRIVATEFIRST && f <= CF_GDIOBJLAST)) continue;
        HANDLE d = GetClipboardData(f);
        const void *p = d ? GlobalLock(d) : nullptr;
        if (!p) continue;
        if (HGLOBAL c = copy(p, GlobalSize(d))) old.push_back({f, c});
        GlobalUnlock(d);
    }
    EmptyClipboard();
    // Keep it out of clipboard history and off the user's other devices.
    const DWORD no = 0;
    for (auto name : {L"ExcludeClipboardContentFromMonitorProcessing", L"CanIncludeInClipboardHistory", L"CanUploadToCloudClipboard"})
        SetClipboardData(RegisterClipboardFormatW(name), copy(&no, sizeof no));
    SetClipboardData(CF_UNICODETEXT, nullptr);
    CloseClipboard();
    const DWORD mine = GetClipboardSequenceNumber();
    const unsigned short ctrl_v[] = {VK_CONTROL, 'V'};
    bool ok = desk_keys(ctrl_v, 2);
    const auto begun = GetTickCount64();
    // Some apps read it twice, so it stays a moment longer.
    while (ok && GetTickCount64() - (it.read ? it.read : begun) < (it.read ? 90u : 700u)) {
        MSG msg;
        while (PeekMessageW(&msg, h, 0, 0, PM_REMOVE)) DispatchMessageW(&msg);
        MsgWaitForMultipleObjects(0, nullptr, FALSE, 5, QS_ALLINPUT);
    }
    // Something copied in the meantime is newer than what was saved.
    const bool ours = GetClipboardOwner() == h || GetClipboardSequenceNumber() == mine;
    if (ours && open_clipboard(h)) {
        EmptyClipboard();
        for (auto &[f, d] : old) if (SetClipboardData(f, d)) d = nullptr;
        CloseClipboard();
    }
    for (auto &[f, d] : old) if (d) GlobalFree(d);
    DestroyWindow(h);
    return it.read != 0;
}
// One key at a time. Many apps scramble letters that arrive faster than this.
bool strike(const std::wstring &s) {
    bool ok = true;
    for (wchar_t c : s) {
        if (c == L'\r') continue;
        std::vector<INPUT> in;
        if (c == L'\n' || c == L'\t') {
            in = {key(c == L'\n' ? VK_RETURN : VK_TAB, false), key(c == L'\n' ? VK_RETURN : VK_TAB, true)};
        } else for (DWORD up : {0ul, static_cast<DWORD>(KEYEVENTF_KEYUP)}) {
            INPUT i{};
            i.type = INPUT_KEYBOARD;
            i.ki.wScan = c;
            i.ki.dwFlags = KEYEVENTF_UNICODE | up;
            i.ki.dwExtraInfo = OURS;
            in.push_back(i);
        }
        ok = send(in) && ok;
        Sleep(12);
    }
    return ok;
}
}
// Text goes in whole by pasting: it is instant and nothing can garble it. Tabs
// and a last Enter are real keys, since they move between fields and submit.
extern "C" bool desk_type(const wchar_t *text) {
    std::wstring part;
    bool ok = true;
    const auto flush = [&] {
        // A letter or two may be a shortcut of the app.
        if (!part.empty()) ok = ((part.size() > 3 && paste(part)) || strike(part)) && ok;
        part.clear();
    };
    std::vector<INPUT> held;
    let_go(held);
    if (!held.empty()) send(held);
    const std::wstring_view all(text);
    const auto last = all.find_last_not_of(L"\r\n");
    for (size_t i = 0; i < all.size(); i++) {
        const wchar_t c = all[i];
        if (c == L'\r') continue;
        if (c == L'\t' || (c == L'\n' && (last == all.npos || i > last))) {
            flush();
            ok = strike(std::wstring(1, c)) && ok;
        } else if (c == L'\n') part += L"\r\n";
        else part += c;
    }
    flush();
    return ok;
}
// The active window as "title\nclass", then the titles of the others.
extern "C" void desk_windows(Text sink, void *arg) {
    HWND front = GetForegroundWindow();
    wchar_t cls[120]{};
    if (front) GetClassNameW(front, cls, 120);
    sink(arg, title(front).c_str());
    sink(arg, cls);
    for (HWND w : windows()) if (w != front) sink(arg, title(w).c_str());
}
extern "C" size_t desk_front() { return reinterpret_cast<size_t>(GetForegroundWindow()); }
extern "C" bool desk_focus(const wchar_t *want) {
    const auto w = lower(want);
    for (HWND h : windows()) if (lower(title(h)).find(w) != std::wstring::npos) return raise(h);
    return false;
}
// If this app is in front, hand the foreground to the window behind it.
extern "C" void desk_yield() {
    if (!own(GetForegroundWindow())) return;
    auto all = windows();
    for (HWND h : all) if (!IsIconic(h)) { raise(h); return; }
    if (HWND shell = GetShellWindow()) SetForegroundWindow(shell);
}
struct App { std::wstring name, id; };
// Every installed app. Listing them is slow, so it happens once.
const std::vector<App> &installed() {
    static std::vector<App> apps;
    static std::once_flag once;
    std::call_once(once, [] {
        com();
        ComPtr<IShellItem> folder;
        ComPtr<IEnumShellItems> items;
        if (FAILED(SHGetKnownFolderItem(FOLDERID_AppsFolder, KF_FLAG_DEFAULT, nullptr, IID_PPV_ARGS(&folder)))
            || FAILED(folder->BindToHandler(nullptr, BHID_EnumItems, IID_PPV_ARGS(&items)))) return;
        ComPtr<IShellItem> it;
        while (items->Next(1, it.ReleaseAndGetAddressOf(), nullptr) == S_OK) {
            LPWSTR name = nullptr, id = nullptr;
            if (SUCCEEDED(it->GetDisplayName(SIGDN_NORMALDISPLAY, &name)) && SUCCEEDED(it->GetDisplayName(SIGDN_PARENTRELATIVEPARSING, &id)))
                apps.push_back({lower(name), id});
            CoTaskMemFree(name);
            CoTaskMemFree(id);
        }
    });
    return apps;
}
extern "C" bool desk_has_app(const wchar_t *name) {
    const auto want = lower(name);
    for (auto &a : installed()) if (a.name == want) return true;
    return false;
}
// Opens an installed app by name, or any file, folder, address or program.
extern "C" bool desk_open(const wchar_t *target) {
    com();
    const auto want = lower(target);
    AllowSetForegroundWindow(ASFW_ANY);
    std::wstring found;
    if (want.find_first_of(L":\\/") == std::wstring::npos) {
        size_t best = SIZE_MAX;
        for (auto &a : installed()) {
            const auto at = a.name.find(want);
            if (at == std::wstring::npos) continue;
            const size_t score = at * 1000 + a.name.size(); // earliest, then shortest
            if (score < best) { best = score; found = L"shell:AppsFolder\\" + a.id; }
        }
    }
    return reinterpret_cast<INT_PTR>(ShellExecuteW(nullptr, L"open", found.empty() ? target : found.c_str(), nullptr, nullptr, SW_SHOWNORMAL)) > 32;
}
extern "C" void desk_draw(int kind, int x, int y, int tx, int ty, int ms, unsigned color, const wchar_t *text) {
    PostThreadMessageW(service, DRAW, 0, reinterpret_cast<LPARAM>(new Shape{kind, x, y, tx, ty, ms ? GetTickCount64() + ms : 0, color, text}));
}
extern "C" void desk_undraw() { PostThreadMessageW(service, UNDRAW, 0, 0); }
extern "C" bool desk_confirm(const wchar_t *what) {
    return MessageBoxW(nullptr, what, L"Emancipated: allow this action?", MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2 | MB_TOPMOST | MB_SETFOREGROUND) == IDYES;
}
