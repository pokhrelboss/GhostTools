#define NOMINMAX
#include <windows.h>
#include <gdiplus.h>
#include <shlobj.h>
#include <shobjidl.h>
#include <winrt/Windows.Foundation.h>
#include <winrt/Windows.Media.Control.h>
#include <string>
#include <vector>
#include <algorithm>
#include <deque>
#include <cmath>

using namespace std;
using namespace winrt::Windows::Media::Control;

// Only the media title is read, and only while Island is enabled.
extern "C" void q_track(wchar_t* out, int size) noexcept {
    try {
        static thread_local auto manager=[](){
            winrt::init_apartment();
            return GlobalSystemMediaTransportControlsSessionManager::RequestAsync().get();
        }();
        auto session=manager.GetCurrentSession();
        if(!session)return;
        auto props=session.TryGetMediaPropertiesAsync().get();
        wstring s=props.Title().c_str();
        if(!props.Artist().empty())s+=L"  ·  "+wstring(props.Artist().c_str());
        wcsncpy_s(out,size,s.c_str(),_TRUNCATE);
    }catch(...){}
}

// Shell owns the native copy drag. The source never requests a move or deletion.
extern "C" int q_drag(const wchar_t* paths) noexcept {
    if(FAILED(OleInitialize(nullptr)))return 0;
    vector<LPCITEMIDLIST> ids;
    int success=0;
    try {
        for(auto p=paths;*p;p+=wcslen(p)+1){
            auto id=ILCreateFromPathW(p);
            if(!id)throw 1;
            ids.push_back(id);
        }
        winrt::com_ptr<IShellItemArray> items;
        winrt::com_ptr<IDataObject> data;
        if(!ids.empty() && SUCCEEDED(SHCreateShellItemArrayFromIDLists(UINT(ids.size()),ids.data(),items.put()))
            && SUCCEEDED(items->BindToHandler(nullptr,BHID_DataObject,IID_PPV_ARGS(data.put())))){
            DWORD effect=0;
            success=SHDoDragDrop(nullptr,data.get(),nullptr,DROPEFFECT_COPY,&effect)==DRAGDROP_S_DROP;
        }
    }catch(...){}
    for(auto id:ids)ILFree(const_cast<LPITEMIDLIST>(id));
    OleUninitialize();
    return success;
}

struct Surface;
struct Zone : IDropTarget {
    Surface* owner;
    HWND h{};
    int kind, width=0, height=0, hover=-1;
    float scale=1;
    bool visible=false, dragging=false, redraw=true;
    LONG refs=1;
    Zone(Surface* s,int k);
    ~Zone(){if(h){RevokeDragDrop(h);DestroyWindow(h);}}
    HRESULT STDMETHODCALLTYPE QueryInterface(REFIID id,void** out) override {
        *out=nullptr;
        if(id!=IID_IUnknown && id!=IID_IDropTarget)return E_NOINTERFACE;
        *out=static_cast<IDropTarget*>(this);AddRef();return S_OK;
    }
    ULONG STDMETHODCALLTYPE AddRef() override {return InterlockedIncrement(&refs);}
    ULONG STDMETHODCALLTYPE Release() override {return InterlockedDecrement(&refs);}
    HRESULT STDMETHODCALLTYPE DragEnter(IDataObject* obj,DWORD,POINTL p,DWORD* effect) override;
    HRESULT STDMETHODCALLTYPE DragOver(DWORD,POINTL p,DWORD* effect) override;
    HRESULT STDMETHODCALLTYPE DragLeave() override;
    HRESULT STDMETHODCALLTYPE Drop(IDataObject* obj,DWORD,POINTL p,DWORD* effect) override;
    bool paint();
    void show(bool on,int x,int y,int w,int ht,bool dirty);
    int hit(int x,int y);
    void action(int n);
    static LRESULT CALLBACK proc(HWND h,UINT m,WPARAM w,LPARAM l);
};
struct Surface {
    deque<wstring> events;
    Zone island{this,0}, portal{this,1}, pocket{this,2};
    wstring status, stats, track, files;
    int count=0, flags=0,prevX=0,dir=0,turns=0,edge=1;
    ULONGLONG pocketUntil=0,shake=0,expandedUntil=0;
    POINT pos{};
    float open=0;
    bool registered=false;
    bool en() const{return flags&16;}
    ~Surface(){if(registered)UnregisterHotKey(nullptr,91);}
    void tick(int f,const wchar_t* label,const wchar_t* info,const wchar_t* song,const wchar_t* paths,int n);
};
static FORMATETC format(CLIPFORMAT id){return {id,nullptr,DVASPECT_CONTENT,-1,TYMED_HGLOBAL};}
HRESULT Zone::DragEnter(IDataObject* obj,DWORD,POINTL p,DWORD* effect){
    auto files=format(CF_HDROP),text=format(CF_UNICODETEXT);
    redraw=true;
    dragging=obj->QueryGetData(&files)==S_OK || (kind!=2 && obj->QueryGetData(&text)==S_OK);
    return DragOver(0,p,effect);
}
HRESULT Zone::DragOver(DWORD,POINTL p,DWORD* effect){
    *effect=dragging?(*effect&DROPEFFECT_COPY):0;
    POINT pt{p.x,p.y};ScreenToClient(h,&pt);
    int n=hit(pt.x,pt.y);
    if(n!=hover){hover=n;redraw=true;}
    return S_OK;
}
HRESULT Zone::DragLeave(){
    dragging=false;hover=-1;redraw=true;return S_OK;
}
HRESULT Zone::Drop(IDataObject* obj,DWORD,POINTL p,DWORD* effect){
    DragOver(0,p,effect);
    if(*effect){
        STGMEDIUM st{};
        auto files=format(CF_HDROP),text=format(CF_UNICODETEXT);
        *effect=0;
        if(SUCCEEDED(obj->GetData(&files,&st))){
            auto drop=static_cast<HDROP>(st.hGlobal);
            auto count=DragQueryFileW(drop,0xffffffff,nullptr,0);
            wstring event=kind==1 || (kind==0 && hover==1)?L"portal":
                kind==0 && hover==2?L"zip":kind==0 && hover==3?L"convert":L"pocket";
            for(UINT i=0;i<count && i<1000;i++){
                wstring name(DragQueryFileW(drop,i,nullptr,0)+1,0);
                if(DragQueryFileW(drop,i,name.data(),UINT(name.size())))event+=L"\n"+wstring(name.c_str());
            }
            ReleaseStgMedium(&st);
            if(count && count<=1000){owner->events.push_back(event);*effect=DROPEFFECT_COPY;}
        }else if(kind!=2 && SUCCEEDED(obj->GetData(&text,&st))){
            if(auto ptr=static_cast<const wchar_t*>(GlobalLock(st.hGlobal))){
                auto len=wcsnlen_s(ptr,std::min<size_t>(16000,GlobalSize(st.hGlobal)/2));
                owner->events.push_back(L"text\n"+wstring(ptr,len));
                GlobalUnlock(st.hGlobal);*effect=DROPEFFECT_COPY;
            }
            ReleaseStgMedium(&st);
        }
    }
    return DragLeave();
}
Zone::Zone(Surface* s,int k):owner(s),kind(k){
    WNDCLASSW cls{};
    cls.hInstance=GetModuleHandleW(nullptr);cls.lpfnWndProc=proc;
    cls.lpszClassName=L"GhostTools.Surface";cls.hCursor=LoadCursorW(nullptr,MAKEINTRESOURCEW(32649));
    RegisterClassW(&cls);
    h=CreateWindowExW(WS_EX_LAYERED|WS_EX_TOOLWINDOW|WS_EX_TOPMOST|WS_EX_NOACTIVATE,
        cls.lpszClassName,L"GhostTools",WS_POPUP,0,0,0,0,nullptr,nullptr,cls.hInstance,nullptr);
    if(!h)return;
    SetWindowLongPtrW(h,GWLP_USERDATA,LONG_PTR(this));
    SetWindowDisplayAffinity(h,WDA_EXCLUDEFROMCAPTURE);
    if(FAILED(RegisterDragDrop(h,this)))s->events.push_back(L"dropError");
}
int Zone::hit(int x,int y){
    x=int(x/scale);y=int(y/scale);
    if(kind==2)return x>width/scale-43?5:0;
    if(kind==1)return 1;
    if(height/scale<120 || y<81 || y>125)return -1;
    if(dragging)return clamp(int((x-14)*4/(width/scale-28)),0,3);
    return x>=193?3:clamp((x-20)/54,0,2);
}
void Zone::action(int n){
    if(kind==1)return;
    if(kind==2){
        if(n==5){owner->pocketUntil=0;owner->flags&=~4;owner->events.push_back(L"closePocket");}
        else owner->events.push_back(L"openPocket");
        return;
    }
    if(n<0){owner->events.push_back(L"openIsland");return;}
    if(n==3){owner->events.push_back(L"openPocket");return;}
    INPUT keys[2]{};
    keys[0].type=keys[1].type=INPUT_KEYBOARD;
    keys[0].ki.wVk=keys[1].ki.wVk=n==0?VK_MEDIA_PREV_TRACK:n==1?VK_MEDIA_PLAY_PAUSE:VK_MEDIA_NEXT_TRACK;
    keys[1].ki.dwFlags=KEYEVENTF_KEYUP;
    SendInput(2,keys,sizeof(INPUT));
}
LRESULT CALLBACK Zone::proc(HWND h,UINT m,WPARAM w,LPARAM l){
    auto z=reinterpret_cast<Zone*>(GetWindowLongPtrW(h,GWLP_USERDATA));
    if(z){
        if(m==WM_PAINT){ValidateRect(h,nullptr);return 0;}
        if(m==WM_ERASEBKGND)return 1;
        if(m==WM_MOUSEACTIVATE)return MA_NOACTIVATE;
        if(m==WM_CLOSE)return 0;
        if(m==WM_LBUTTONDOWN){
            int n=z->hit(LOWORD(l),HIWORD(l));
            if(z->kind==2 && n==0 && z->owner->count){
                POINT p{};GetCursorPos(&p);
                if(DragDetect(h,p)){q_drag(z->owner->files.c_str());return 0;}
            }
            z->action(n);return 0;
        }
    }
    return DefWindowProcW(h,m,w,l);
}
namespace {
struct GraphicsRuntime {
    ULONG_PTR token{};
    GraphicsRuntime(){Gdiplus::GdiplusStartupInput input;Gdiplus::GdiplusStartup(&token,&input,nullptr);}
    ~GraphicsRuntime(){if(token)Gdiplus::GdiplusShutdown(token);}
};
void render(BYTE* pixels,int w,int h,float scale,int kind,int hover,bool drag,bool en,
            const wstring& status,const wstring& stats,const wstring& track,int count){
    using namespace Gdiplus;
    static GraphicsRuntime runtime;
    if(!runtime.token)return;
    Bitmap image(w,h,4*w,PixelFormat32bppPARGB,pixels);
    Graphics g(&image);
    g.Clear(Color(0u));
    g.SetSmoothingMode(SmoothingModeAntiAlias);
    g.SetTextRenderingHint(TextRenderingHintAntiAliasGridFit);
    g.ScaleTransform(scale,scale);
    float W=w/scale,H=h/scale;
    const ARGB mint=0xff75edbd,white=0xfff6f7fa,muted=0xffaaafbe,panel=0xff13151c;
    auto box=[&](float x,float y,float a,float b,float radius,ARGB color){
        float d=min(radius*2,min(a,b));
        GraphicsPath p;
        p.AddArc(x,y,d,d,180,90);p.AddArc(x+a-d,y,d,d,270,90);
        p.AddArc(x+a-d,y+b-d,d,d,0,90);p.AddArc(x,y+b-d,d,d,90,90);p.CloseFigure();
        SolidBrush brush{Color(color)};g.FillPath(&brush,&p);
    };
    auto label=[&](float x,float y,float a,float b,const wstring& text,float sz,ARGB color,bool center=false,bool bold=true){
        Font font(L"Segoe UI",sz,bold?FontStyleBold:FontStyleRegular,UnitPixel);
        StringFormat format;format.SetFormatFlags(StringFormatFlagsNoWrap);
        format.SetAlignment(center?StringAlignmentCenter:StringAlignmentNear);
        format.SetLineAlignment(StringAlignmentCenter);format.SetTrimming(StringTrimmingEllipsisCharacter);
        SolidBrush ink{Color(color)};
        g.DrawString(text.c_str(),-1,&font,RectF(x,y,a,b),&format,&ink);
    };
    auto line=[&](float x,float y,float a,float b,ARGB color){
        Pen pen(Color(color),1.7f);pen.SetLineCap(LineCapRound,LineCapRound,DashCapRound);
        g.DrawLine(&pen,x,y,a,b);
    };
    auto wave=[&](float x,float y,ARGB color){
        int heights[]={6,13,20,10,15};
        for(int i=0;i<5;i++)box(x+i*4,y-heights[i]*.5f,2.6f,float(heights[i]),1.3f,color);
    };
    float r=kind==1?23.f:kind==2?19.f:21.f;
    for(int i=5;i>0;i--)box(6.f-i,7.f-i,W-12+2*i,H-14+2*i,r+i,0x10000000);
    box(5,5,W-10,H-12,r,drag?mint:0xff434652);
    box(6,6,W-12,H-14,r-1,drag?0xff12322c:panel);
    if(kind==0){
        bool rec=status.starts_with(L"REC");
        ARGB accent=rec?0xffff717e:mint;
        wave(21,24,accent);
        label(49,6,W-91,36,status,13,white);
        box(W-35,21,16,6,3,0xff444854);
        if(H<120)return;
        if(drag){
            label(15,45,W-30,29,en?L"Drop on an action":L"Pusť na vybranou akci",14,mint,true);
            const wchar_t* names[]={L"Pocket",L"Portal",L"ZIP",en?L"Convert":L"Převést"};
            for(int i=0;i<4;i++){
                float a=(W-28)/4,x=14+i*a;
                box(x+2,83,a-4,38,12,hover==i?mint:0xff27423f);
                label(x+2,83,a-4,38,names[i],13,hover==i?panel:white,true);
            }
            return;
        }
        label(18,39,W-36,20,track==status || track.empty()?(en?L"Media controls":L"Ovládání médií"):track,12,muted,false,false);
        label(18,58,W-36,20,stats,12,mint);
        for(int i=0;i<3;i++){
            float x=47.f+i*54;
            ARGB ink=i==1?panel:white;
            box(x-19,85,38,36,18,i==1?(hover==1?white:mint):(hover==i?0xff434753:0xff262933));
            float dir=i==0?-1.f:1.f;
            PointF tri[]={{x-4*dir,96},{x+6*dir,103},{x-4*dir,110}};
            SolidBrush brush{Color(ink)};g.FillPolygon(&brush,tri,3);
            if(i!=1)line(x+6*dir,97,x+6*dir,109,ink);
        }
        box(199,85,W-218,36,16,hover==3?0xff434753:0xff262933);
        label(199,85,W-218,36,L"Pocket   ·   "+to_wstring(count),13,white,true);
    }else if(kind==1){
        float x=W/2;
        box(x-22,19,44,44,16,drag?mint:0xff213d37);
        auto ink=drag?panel:mint;
        box(x-6,29,15,24,4,ink);box(x-4,31,11,20,2,drag?mint:0xff213d37);
        line(x-14,41,x+2,41,ink);line(x-2,37,x+2,41,ink);line(x-2,45,x+2,41,ink);
        label(7,68,W-14,20,L"Portal",15,white,true);
        label(7,90,W-14,18,en?L"Drop here":L"Pusť sem",12,mint,true,false);
    }else{
        box(17,17,40,40,13,drag?mint:0xff263c37);
        auto ink=drag?panel:mint;
        for(int i=0;i<3;i++){
            float y=27.f+4*i;
            box(29-i*2.f,y,16.f+4*i,13,3,ink);
            box(31-i*2.f,y+2,12.f+4*i,9,2,drag?mint:0xff263c37);
        }
        label(66,15,69,22,L"Pocket",15,white);
        box(128,17,37,19,9,0xff263c37);
        label(128,17,37,19,to_wstring(count),12,mint,true);
        label(66,37,W-108,19,drag?(en?L"Add files":L"Přidat soubory"):count?(en?L"Drag out or open":L"Přetáhni nebo otevři"):(en?L"Drop files here":L"Přetáhni sem soubory"),12,muted,false,false);
        float x=W-27;
        box(x-12,25,24,24,12,hover==5?0xff52414b:0xff272932);
        line(x-4,33,x+4,41,hover==5?white:muted);line(x+4,33,x-4,41,hover==5?white:muted);
    }
}
}
extern "C" void q_preview(BYTE* pixels,int w,int h,int kind,bool en,bool drag,const wchar_t* title,const wchar_t* stats,int count){
    render(pixels,w,h,2,kind,drag?1:-1,drag,en,title,stats,L"",count);
}
bool Zone::paint(){
    bool ok=false;
    BITMAPINFO info{};
    auto& head=info.bmiHeader;head.biSize=sizeof(head);head.biWidth=width;head.biHeight=-height;
    head.biPlanes=1;head.biBitCount=32;
    auto dc=CreateCompatibleDC(nullptr);
    void* bits=nullptr;
    auto bitmap=CreateDIBSection(dc,&info,DIB_RGB_COLORS,&bits,nullptr,0);
    if(bitmap){
        auto old=SelectObject(dc,bitmap);
        render(static_cast<BYTE*>(bits),width,height,scale,kind,hover,dragging,owner->en(),
            owner->status,owner->stats,owner->track,owner->count);
        SIZE size{width,height};POINT origin{};
        BLENDFUNCTION blend{AC_SRC_OVER,0,255,AC_SRC_ALPHA};
        ok=UpdateLayeredWindow(h,nullptr,nullptr,&size,dc,&origin,0,&blend,ULW_ALPHA)!=FALSE;
        SelectObject(dc,old);DeleteObject(bitmap);
    }
    DeleteDC(dc);
    return ok;
}
void Zone::show(bool on,int x,int y,int w,int ht,bool dirty){
    if(!h)return;
    if(!on){if(visible)ShowWindow(h,SW_HIDE);visible=false;return;}
    RECT r{};GetWindowRect(h,&r);
    bool resized=w!=width || ht!=height;
    width=w;height=ht;
    if(!visible || resized || r.left!=x || r.top!=y)
        SetWindowPos(h,HWND_TOPMOST,x,y,w,ht,SWP_NOACTIVATE|SWP_SHOWWINDOW);
    if(dirty || resized || !visible || redraw){redraw=!paint();}
    visible=true;
}
static bool fullscreen() {
    HWND h=GetForegroundWindow();RECT r{};MONITORINFO info{sizeof(info)};
    if(!h || h==GetShellWindow() || h==GetDesktopWindow() || IsIconic(h) ||
        !GetWindowRect(h,&r) || !GetMonitorInfoW(MonitorFromWindow(h,MONITOR_DEFAULTTONEAREST),&info))return false;
    auto m=info.rcMonitor;
    return abs(r.left-m.left)<3 && abs(r.right-m.right)<3 && abs(r.top-m.top)<3 && abs(r.bottom-m.bottom)<3;
}
void Surface::tick(int f,const wchar_t* label,const wchar_t* info,const wchar_t* song,const wchar_t* paths,int n){
    MSG msg{};
    while(PeekMessageW(&msg,nullptr,0,0,PM_REMOVE)){
        if(msg.message==WM_HOTKEY && msg.wParam==91)events.push_back(L"snapshot");
        else{TranslateMessage(&msg);DispatchMessageW(&msg);}
    }
    bool dirty=flags!=f || status!=label || stats!=info || track!=song || n!=count;
    if((flags^f)&8){
        if(f&8){
            registered=RegisterHotKey(nullptr,91,MOD_ALT|MOD_SHIFT|MOD_NOREPEAT,VK_F10);
            if(!registered)events.push_back(L"keyError");
        }else if(registered){UnregisterHotKey(nullptr,91);registered=false;}
    }
    flags=f;status=label;stats=info;track=song;count=n;
    if(paths){files=paths;replace(files.begin(),files.end(),L'\n',wchar_t(0));files.push_back(0);}
    POINT p{};GetCursorPos(&p);
    auto now=GetTickCount64();
    const bool held=(GetAsyncKeyState(VK_LBUTTON)&0x8000)!=0;
    const bool hide=(flags&32) && fullscreen();
    RECT r{};GetWindowRect(island.h,&r);
    const int center=GetSystemMetrics(SM_CXSCREEN)/2;
    if((island.visible && PtInRect(&r,p)) || (abs(p.x-center)<96 && p.y>=0 && p.y<38))expandedUntil=now+320;
    bool expand=now<expandedUntil || island.dragging;
    open=clamp(open+(expand?.125f:-.125f),0.f,1.f);
    float eased=open*open*(3-2*open);
    float scale=GetDpiForSystem()/96.f;
    island.scale=portal.scale=pocket.scale=scale;
    auto px=[scale](float v){return int(round(v*scale));};
    int w=px(230+eased*140);
    int hovered=island.hit(p.x-r.left,p.y-r.top);
    if(!PtInRect(&r,p))hovered=-1;
    if(island.hover!=hovered){dirty=true;island.hover=hovered;}
    island.show((flags&1)&&!hide,center-w/2,0,w,px(50+eased*86),dirty);
    MONITORINFO mi{sizeof(mi)};
    GetMonitorInfoW(MonitorFromPoint(p,MONITOR_DEFAULTTONEAREST),&mi);
    auto m=mi.rcMonitor;
    if(held && (flags&2) && !hide){
        if(p.x<m.left+20)edge=-1;
        if(p.x>=m.right-20)edge=1;
    }
    bool nearEdge=edge==1?p.x>=m.right-(portal.visible?px(112):20):p.x<m.left+(portal.visible?px(112):20);
    if(!portal.visible)pos.y=clamp(int(p.y)-px(62),int(m.top),int(max(m.top,m.bottom-px(124))));
    portal.show((flags&2)&&!hide&&held&&nearEdge,edge==1?m.right-px(104)+px(6):m.left-px(6),pos.y,px(104),px(124),dirty);
    if(held && (flags&64) && !hide){
        if(now-shake>700){turns=dir=0;prevX=p.x;shake=now;}
        if(abs(p.x-prevX)>42){
            int d=p.x>prevX?1:-1;
            if(dir && d!=dir)turns++;
            prevX=p.x;dir=d;
            if(turns>=3){pocketUntil=now+6500;turns=0;}
        }
    }else{turns=dir=0;prevX=p.x;shake=now;}
    static thread_local POINT pocketPos{};
    if(!pocket.visible || ((flags&4) && now>pocketUntil)){
        pocketPos.x=clamp(int(p.x)-px(116),int(m.left),int(max(m.left,m.right-px(232))));
        pocketPos.y=clamp(int(p.y)-px(37),int(m.top),int(max(m.top,m.bottom-px(76))));
    }
    if((flags&4) && now>=pocketUntil){pocketPos.x=GetSystemMetrics(SM_CXSCREEN)-px(248);pocketPos.y=GetSystemMetrics(SM_CYSCREEN)/2+80;}
    int closeHover=p.x>pocketPos.x+px(189)&&p.x<pocketPos.x+px(228)&&abs(p.y-pocketPos.y-px(37))<px(18)?5:-1;
    if(closeHover!=pocket.hover){pocket.hover=closeHover;pocket.redraw=true;}
    pocket.show(((flags&4)||now<pocketUntil)&&!hide,pocketPos.x,pocketPos.y,px(232),px(76),dirty);
}
extern "C" Surface* q_surface(){
    if(FAILED(OleInitialize(nullptr)))return nullptr;
    return new Surface;
}
extern "C" int q_tick(Surface* s,int flags,const wchar_t* status,const wchar_t* stats,const wchar_t* track,const wchar_t* files,int count){
    s->tick(flags,status,stats,track,files,count);
    return s->open>0 && s->open<1 ? 18 : (flags&71)?42:160;
}
extern "C" const wchar_t* q_event(Surface* s){
    static thread_local wstring event;
    if(s->events.empty())return nullptr;
    event=move(s->events.front());s->events.pop_front();return event.c_str();
}
extern "C" void q_close(Surface* s){delete s;OleUninitialize();}

// Offscreen integration check for the same shell data object and OLE drop format.
extern "C" bool q_test_drop(Surface* s,const wchar_t* path) {
    for(auto zone:{&s->island,&s->portal,&s->pocket}){
        zone->width=zone->kind==0?370:zone->kind==1?104:232;
        zone->height=zone->kind==0?136:zone->kind==1?124:76;
        if(!zone->paint())return false;
    }
    auto id=ILCreateFromPathW(path);
    if(!id)return false;
    LPCITEMIDLIST ids[]={id};
    winrt::com_ptr<IShellItemArray> items;
    winrt::com_ptr<IDataObject> data;
    auto hr=SHCreateShellItemArrayFromIDLists(1,ids,items.put());
    ILFree(id);
    if(FAILED(hr) || FAILED(items->BindToHandler(nullptr,BHID_DataObject,IID_PPV_ARGS(data.put()))))return false;
    DWORD effect=DROPEFFECT_COPY;
    s->pocket.DragEnter(data.get(),MK_LBUTTON,{0,0},&effect);
    s->pocket.Drop(data.get(),0,{0,0},&effect);
    return effect==DROPEFFECT_COPY;
}
