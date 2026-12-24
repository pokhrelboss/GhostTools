// PDH counters are sampled on one worker. Never block the UI or the capture thread.
#define NOMINMAX
#include <windows.h>
#include <pdh.h>
#include <pdhmsg.h>
#include <dxgi.h>
#include <algorithm>
#include <map>
#include <vector>
#include <string>
#include <cmath>

struct Sample {
    double cpu, ram, disk, gpu, vram, capacity, temperature, processCpu, io, processGpu;
    wchar_t cpuName[80], ioName[80], gpuName[80];
};

static std::wstring processName(DWORD pid) {
    wchar_t path[1024];
    DWORD size = ARRAYSIZE(path);
    auto h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION,FALSE,pid);
    if (!h) return L"PID " + std::to_wstring(pid);
    bool ok = QueryFullProcessImageNameW(h,0,path,&size);
    CloseHandle(h);
    if (!ok) return L"PID " + std::to_wstring(pid);
    auto name = wcsrchr(path,L'\\');
    return name ? name+1 : path;
}

struct Meter {
    PDH_HQUERY query{};
    PDH_HCOUNTER cpu{}, disk{}, gpu{}, vram{}, process{}, io{};
    double capacity = 0;
    HMODULE nv = nullptr;
    void* device = nullptr;
    struct Rates {unsigned gpu, memory;};
    int (*utilization)(void*,Rates*) = nullptr;
    int (*temperature)(void*, unsigned, unsigned*) = nullptr;
    int (*shutdown)() = nullptr;
    int cores = 1;
    Meter() {
        cores = std::max(1,int(GetActiveProcessorCount(ALL_PROCESSOR_GROUPS)));
        if (PdhOpenQueryW(nullptr,0,&query) == ERROR_SUCCESS) {
            auto add = [&](auto name, auto& c) {
                if(PdhAddEnglishCounterW(query,name,0,&c)!=ERROR_SUCCESS)c=nullptr;
            };
            add(L"\\Processor(_Total)\\% Processor Time",cpu);
            add(L"\\PhysicalDisk(_Total)\\% Idle Time",disk);
            add(L"\\GPU Engine(*)\\Utilization Percentage",gpu);
            add(L"\\GPU Adapter Memory(*)\\Dedicated Usage",vram);
            add(L"\\Process(*)\\% Processor Time",process);
            add(L"\\Process(*)\\IO Data Bytes/sec",io);
            PdhCollectQueryData(query);
        }
        IDXGIFactory1* factory{};
        if(SUCCEEDED(CreateDXGIFactory1(IID_PPV_ARGS(&factory)))) {
            IDXGIAdapter1* adapter{};
            for(UINT i=0;factory->EnumAdapters1(i,&adapter)==S_OK;i++) {
                DXGI_ADAPTER_DESC1 desc{};
                if(SUCCEEDED(adapter->GetDesc1(&desc)) && !(desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE))
                    capacity += double(desc.DedicatedVideoMemory);
                adapter->Release();
            }
            factory->Release();
        }
        nv=LoadLibraryExW(L"nvml.dll",nullptr,LOAD_LIBRARY_SEARCH_SYSTEM32);
        if(nv) {
            auto init=reinterpret_cast<int(*)()>(GetProcAddress(nv,"nvmlInit_v2"));
            auto get=reinterpret_cast<int(*)(unsigned,void**)>(GetProcAddress(nv,"nvmlDeviceGetHandleByIndex_v2"));
            utilization=reinterpret_cast<decltype(utilization)>(GetProcAddress(nv,"nvmlDeviceGetUtilizationRates"));
            temperature=reinterpret_cast<decltype(temperature)>(GetProcAddress(nv,"nvmlDeviceGetTemperature"));
            auto close=reinterpret_cast<decltype(shutdown)>(GetProcAddress(nv,"nvmlShutdown"));
            if(init && get && close && temperature && !init()){
                shutdown=close;
                if(get(0,&device))device=nullptr;
            }
        }
    }
    ~Meter(){
        if(query)PdhCloseQuery(query);
        if(shutdown)shutdown();
        if(nv)FreeLibrary(nv);
    }
    static double single(PDH_HCOUNTER c) {
        PDH_FMT_COUNTERVALUE v{};
        if(c && !PdhGetFormattedCounterValue(c,PDH_FMT_DOUBLE,nullptr,&v) && v.CStatus<=1)
            return std::clamp(v.doubleValue,0.,100.);
        return -1;
    }
    template<class F> static bool each(PDH_HCOUNTER c, F callback) {
        DWORD bytes=0,count=0,flags=PDH_FMT_DOUBLE|PDH_FMT_NOCAP100;
        if(!c || PdhGetFormattedCounterArrayW(c,flags,&bytes,&count,nullptr)!=PDH_MORE_DATA || bytes>32*1024*1024)return false;
        std::vector<BYTE> storage(bytes);
        auto items=reinterpret_cast<PDH_FMT_COUNTERVALUE_ITEM_W*>(storage.data());
        if(PdhGetFormattedCounterArrayW(c,flags,&bytes,&count,items))return false;
        for(DWORD i=0;i<count;i++){
            auto& v=items[i].FmtValue;
            if(v.CStatus<=1 && std::isfinite(v.doubleValue) && v.doubleValue>0)
                callback(items[i].szName,v.doubleValue);
        }
        return count>0;
    }
    void read(Sample& s) {
        s={};
        s.cpu=s.disk=s.gpu=s.vram=s.ram=s.temperature=-1;
        s.capacity=capacity;
        MEMORYSTATUSEX m{sizeof(m)};
        if(GlobalMemoryStatusEx(&m))s.ram=m.dwMemoryLoad;
        unsigned temp=0;
        if(device && !temperature(device,0,&temp) && temp>0 && temp<150)s.temperature=temp;
        Rates rates{};
        if(device && utilization && !utilization(device,&rates) && rates.gpu<=100)s.gpu=rates.gpu;
        if(!query || PdhCollectQueryData(query))return;
        s.cpu=single(cpu);
        double idle=single(disk);
        if(idle>=0)s.disk=100-idle;
        double used=0;
        if(each(vram,[&](auto,double x){used+=x;}))s.vram=used;
        std::map<std::wstring,double> engines;
        DWORD topPid=0;
        if(each(gpu,[&](const wchar_t* name,double x){
            auto engine=wcsstr(name,L"_luid_");
            if(!engine)return;
            engines[engine]+=x;
            if(x>s.processGpu && wcsncmp(name,L"pid_",4)==0) {
                topPid=wcstoul(name+4,nullptr,10);
                s.processGpu=x;
            }
        })){
            if(!engines.empty() || s.gpu<0)s.gpu=0;
            for(auto& e:engines)s.gpu=std::max(s.gpu,std::min(100.,e.second));
            if(topPid)wcsncpy_s(s.gpuName,processName(topPid).c_str(),_TRUNCATE);
        }
        auto top=[](const wchar_t* name,double x,double& best,wchar_t (&label)[80]){
            if(x>best && _wcsicmp(name,L"_Total") && _wcsicmp(name,L"Idle")){
                best=x;
                wcsncpy_s(label,name,_TRUNCATE);
            }
        };
        each(process,[&](auto name,double x){top(name,x/cores,s.processCpu,s.cpuName);});
        each(io,[&](auto name,double x){top(name,x,s.io,s.ioName);});
    }
};
extern "C" void* q_meter() noexcept {try{return new Meter;}catch(...){return nullptr;}}
extern "C" void q_sample(Meter* meter,Sample* data) noexcept {try{meter->read(*data);}catch(...){}}
extern "C" void q_free_meter(Meter* meter) {delete meter;}
