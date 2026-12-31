#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <windows.h>
#include <d3d11.h>
#include <windows.graphics.capture.interop.h>
#include <windows.graphics.directx.direct3d11.interop.h>
#include <winrt/Windows.Foundation.h>
#include <winrt/Windows.Graphics.Capture.h>
#include <winrt/Windows.Graphics.DirectX.Direct3D11.h>
#include <winrt/Windows.Graphics.Imaging.h>
#include <winrt/Windows.Media.Ocr.h>
#include <winrt/Windows.Storage.Streams.h>
#include <atomic>
#pragma comment(lib,"windowsapp.lib")
#pragma comment(lib,"d3d11.lib")
using namespace winrt;
using namespace winrt::Windows::Graphics;
using namespace winrt::Windows::Graphics::Capture;
using namespace winrt::Windows::Graphics::Imaging;
using namespace winrt::Windows::Media::Ocr;
using namespace winrt::Windows::Storage::Streams;
using namespace winrt::Windows::Graphics::DirectX;
using namespace winrt::Windows::Graphics::DirectX::Direct3D11;
using ListFn=void(*)(void*,HWND,DWORD,const wchar_t*);
struct List {ListFn fn;void* state;};
extern "C" void reader_windows(ListFn fn,void* state){
    List list{fn,state};
    EnumWindows([](HWND w,LPARAM l)->BOOL{
        DWORD pid=0;
        GetWindowThreadProcessId(w,&pid);
        if(pid==GetCurrentProcessId()||!IsWindowVisible(w)||IsIconic(w))return TRUE;
        wchar_t name[260]{};
        if(GetWindowTextW(w,name,260)>0){
            auto a=reinterpret_cast<List*>(l);
            a->fn(a->state,w,pid,name);
        }
        return TRUE;
    },reinterpret_cast<LPARAM>(&list));
}
// Called only from a dedicated MTA thread. One in-flight OCR request, two frame slots.
extern "C" int reader_run(HWND w,DWORD pid,HWND owner,void* state,
                           bool(*alive)(void*),void(*update)(void*,const wchar_t*,unsigned)){
    try{
        init_apartment(apartment_type::multi_threaded);
        DWORD current=0;
        GetWindowThreadProcessId(w,&current);
        if(!pid||current!=pid||pid==GetCurrentProcessId()||!GraphicsCaptureSession::IsSupported())return 1;
        auto ocr=OcrEngine::TryCreateFromUserProfileLanguages();
        if(!ocr)return 2;
        com_ptr<ID3D11Device> device;
        check_hresult(D3D11CreateDevice(nullptr,D3D_DRIVER_TYPE_HARDWARE,nullptr,D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            nullptr,0,D3D11_SDK_VERSION,device.put(),nullptr,nullptr));
        com_ptr<::IInspectable> raw;
        check_hresult(CreateDirect3D11DeviceFromDXGIDevice(device.as<IDXGIDevice>().get(),raw.put()));
        auto dev=raw.as<IDirect3DDevice>();
        auto factory=get_activation_factory<GraphicsCaptureItem,IGraphicsCaptureItemInterop>();
        GraphicsCaptureItem item{nullptr};
        check_hresult(factory->CreateForWindow(w,guid_of<GraphicsCaptureItem>(),put_abi(item)));
        auto size=item.Size();
        if(size.Width<=0||size.Height<=0||size.Width>4096||size.Height>4096||size.Width*size.Height>8500000)return 3;
        auto pool=Direct3D11CaptureFramePool::CreateFreeThreaded(dev,DirectXPixelFormat::B8G8R8A8UIntNormalized,2,size);
        auto session=pool.CreateCaptureSession(item);
        session.IsCursorCaptureEnabled(false);
        if(!alive(state))return 0;
        session.StartCapture();
        // A small foreground window is cheap. Back off for static and larger surfaces.
        const bool smallFrame=size.Width*size.Height<=1280*900;
        const unsigned active=smallFrame ? 80u : 400u;
        const unsigned idle=smallFrame ? 480u : 1600u;
        unsigned delay=40;
        uint64_t prior=0;
        while(alive(state)&&IsWindowVisible(owner)&&!IsIconic(owner)&&IsWindowVisible(w)&&!IsIconic(w)){
            GetWindowThreadProcessId(w,&current);
            if(current!=pid)break;
            auto frame=pool.TryGetNextFrame();
            if(frame){
                // At most one stale frame can precede the latest one in the two-slot pool.
                if(auto latest=pool.TryGetNextFrame()){frame.Close();frame=std::move(latest);}
                auto actual=frame.ContentSize();
                if(actual.Width!=size.Width||actual.Height!=size.Height)break;
                auto bmp=SoftwareBitmap::CreateCopyFromSurfaceAsync(frame.Surface()).get();
                frame.Close();
                if(!alive(state))break;
                auto buf=bmp.LockBuffer(BitmapBufferAccessMode::Read);
                auto data=buf.CreateReference();
                auto bytes=data.data();
                uint64_t h=1469598103934665603ULL;
                auto desc=buf.GetPlaneDescription(0);
                if(!bytes||desc.StartIndex<0||desc.Stride<size.Width*4||
                   desc.Width<size.Width||desc.Height<size.Height||
                   int64_t(desc.StartIndex)+int64_t(size.Height-1)*desc.Stride+size.Width*4>data.Capacity())return 3;
                for(int y=0;y<size.Height;y+=4)for(int x=0;x<size.Width;x+=4){
                    auto px=bytes+desc.StartIndex+int64_t(y)*desc.Stride+x*4;
                    h=(h^px[0]^((unsigned)px[1]<<8)^((unsigned)px[2]<<16))*1099511628211ULL;
                }
                data.Close();buf.Close();
                if(h!=prior){
                    prior=h;
                    auto start=GetTickCount64();
                    auto text=ocr.RecognizeAsync(bmp).get().Text();
                    if(alive(state))update(state,text.c_str(),static_cast<unsigned>(GetTickCount64()-start));
                    delay=active;
                }else delay=std::min(idle,delay+(smallFrame?80u:200u));
                bmp.Close();
            }else if(prior){delay=std::min(idle,delay+(smallFrame?80u:200u));}
            for(unsigned ms=0;ms<delay&&alive(state);ms+=40)Sleep(40);
        }
        session.Close();pool.Close();return 0;
    }catch(...){return 1;}
}
