// Optional WinDivert 2.2 bandwidth shaper. Only inbound TCP/UDP data is paced.
// No packet contents leave the receive buffer, and packets are sent unchanged.
#define NOMINMAX
#include <winsock2.h>
#include <ws2tcpip.h>
#include <windows.h>
#include <iphlpapi.h>
#include <tlhelp32.h>
#include <shellapi.h>
#include <algorithm>
#include <atomic>
#include <chrono>
#include <cstdint>
#include <string>
#include <thread>
#include <vector>
#include <set>
#include <memory>
#include <mutex>
#include <unordered_map>
#include <evntrace.h>
#include <evntcons.h>

namespace {
using namespace std::chrono;
// Real-time Windows network events. Only PID and received byte counts are
// shared with the UI. No trace file is created.
constexpr size_t MaxSamples=1024;
struct Sample { DWORD pid; DWORD reserved; UINT64 bytes; };
struct Meter {
    volatile LONG generation;
    volatile LONG heartbeat;
    DWORD count;
    Sample samples[MaxSamples];
};
struct Shared {
    volatile LONG64 rate;
    volatile LONG64 total;
    volatile LONG status;
    DWORD owner;
    wchar_t image[MAX_PATH];
    DWORD target;
    UINT64 created;
    Meter meter;
};
struct Traffic {
    std::mutex lock;
    std::unordered_map<DWORD,UINT64> pending;
};
constexpr GUID NetworkProvider={0x7dd42a49,0x5329,0x4832,{0x8d,0xfd,0x43,0xd9,0x79,0x15,0x3a,0x88}};

void WINAPI received(PEVENT_RECORD event) {
    auto& header=event->EventHeader;
    if (!IsEqualGUID(header.ProviderId,NetworkProvider)) return;
    // Microsoft-Windows-Kernel-Network v0: PID, size, destination, source.
    const auto id=header.EventDescriptor.Id;
    if (header.EventDescriptor.Version!=0 || (id!=11 && id!=27 && id!=43 && id!=59)) return;
    const bool v6=id==27 || id==59;
    if (!event->UserData || event->UserDataLength<(v6?40:16)) return;
    auto raw=static_cast<const BYTE*>(event->UserData);
    if (!v6 && raw[8]==127) return;
    static constexpr BYTE loop[16]={0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,1};
    if (v6 && !memcmp(raw+8,loop,sizeof(loop))) return;
    DWORD pid,size;
    memcpy(&pid,raw,sizeof(pid));
    memcpy(&size,raw+4,sizeof(size));
    if (!pid || !size) return;
    auto& t=*static_cast<Traffic*>(event->UserContext);
    std::lock_guard guard(t.lock);
    t.pending[pid]+=size;
}
void publish(Traffic& traffic,Meter& meter,UINT64 elapsed) {
    std::unordered_map<DWORD,UINT64> counts;
    {
        std::lock_guard guard(traffic.lock);
        counts.swap(traffic.pending);
    }
    std::vector<Sample> samples;
    for (auto [pid,bytes]:counts)
        samples.push_back({pid,0,bytes*1000/std::max<UINT64>(elapsed,1)});
    std::sort(samples.begin(),samples.end(),[](auto a,auto b){return a.bytes>b.bytes;});
    InterlockedIncrement(&meter.generation);
    meter.count=static_cast<DWORD>(std::min(MaxSamples,samples.size()));
    std::copy_n(samples.begin(),meter.count,meter.samples);
    InterlockedIncrement(&meter.generation);
}

int measure(Shared* data,HANDLE parent,const wchar_t* key) {
    const std::wstring name=std::wstring(L"GhostTools-Downloads-")+key;
    struct Properties { EVENT_TRACE_PROPERTIES props; wchar_t logger[128]; } p{};
    p.props.Wnode.BufferSize=sizeof(p);
    p.props.Wnode.Flags=WNODE_FLAG_TRACED_GUID;
    p.props.Wnode.ClientContext=1;
    p.props.LogFileMode=EVENT_TRACE_REAL_TIME_MODE;
    p.props.FlushTimer=1;
    p.props.LoggerNameOffset=offsetof(Properties,logger);
    TRACEHANDLE session=0;
    if (StartTraceW(&session,name.c_str(),&p.props)!=ERROR_SUCCESS) return 20;
    auto stop=[&]{ControlTraceW(session,nullptr,&p.props,EVENT_TRACE_CONTROL_STOP);};
    if (EnableTraceEx2(session,&NetworkProvider,EVENT_CONTROL_CODE_ENABLE_PROVIDER,
            TRACE_LEVEL_INFORMATION,0,0,0,nullptr)!=ERROR_SUCCESS) {stop();return 21;}
    Traffic traffic;
    EVENT_TRACE_LOGFILEW log{};
    log.LoggerName=const_cast<wchar_t*>(name.c_str());
    log.ProcessTraceMode=PROCESS_TRACE_MODE_REAL_TIME|PROCESS_TRACE_MODE_EVENT_RECORD;
    log.EventRecordCallback=received;
    log.Context=&traffic;
    auto handle=OpenTraceW(&log);
    if (handle==INVALID_PROCESSTRACE_HANDLE) {stop();return 22;}
    std::atomic<bool> done(false);
    std::thread consumer([&]{ProcessTrace(&handle,1,nullptr,nullptr);done=true;});
    auto previous=GetTickCount64();
    InterlockedExchange(&data->status,1);
    while (!done && data->rate && WaitForSingleObject(parent,100)==WAIT_TIMEOUT) {
        if (GetTickCount()-static_cast<DWORD>(data->meter.heartbeat)>15000) break;
        auto now=GetTickCount64();
        if (now-previous>=1000) {
            publish(traffic,data->meter,now-previous);
            previous=now;
        }
    }
    stop();
    CloseTrace(handle);
    consumer.join();
    return 0;
}

UINT64 birth(HANDLE h) {
    FILETIME created{},exited{},kernel{},user{};
    if (!GetProcessTimes(h,&created,&exited,&kernel,&user)) return 0;
    return (static_cast<UINT64>(created.dwHighDateTime)<<32)|created.dwLowDateTime;
}

struct Session {
    HANDLE mapping = nullptr, process = nullptr;
    Shared* data = nullptr;
    ~Session() {
        if (data) {
            InterlockedExchange64(&data->rate, 0);
            UnmapViewOfFile(data);
        }
        if (mapping) CloseHandle(mapping);
        if (process) CloseHandle(process);
    }
};
std::wstring channel(const wchar_t* key) {
    return std::wstring(L"Local\\GhostToolsLimiter-") + key;
}

struct Api {
    HANDLE (WINAPI *open)(const char*,int,INT16,UINT64);
    BOOL (WINAPI *receive)(HANDLE,void*,UINT,UINT*,void*);
    BOOL (WINAPI *send)(HANDLE,const void*,UINT,UINT*,const void*);
    BOOL (WINAPI *shutdown)(HANDLE,int);
    BOOL (WINAPI *close)(HANDLE);
    bool init(HMODULE dll) {
        open = reinterpret_cast<decltype(open)>(GetProcAddress(dll,"WinDivertOpen"));
        receive = reinterpret_cast<decltype(receive)>(GetProcAddress(dll,"WinDivertRecv"));
        send = reinterpret_cast<decltype(send)>(GetProcAddress(dll,"WinDivertSend"));
        shutdown = reinterpret_cast<decltype(shutdown)>(GetProcAddress(dll,"WinDivertShutdown"));
        close = reinterpret_cast<decltype(close)>(GetProcAddress(dll,"WinDivertClose"));
        return open && receive && send && shutdown && close;
    }
};

// Snapshot owning PIDs, including multiple browser processes with the same executable.
std::set<DWORD> owners(const std::wstring& image) {
    std::set<DWORD> ids;
    HANDLE h = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS,0);
    if (h == INVALID_HANDLE_VALUE) return ids;
    PROCESSENTRY32W e{};
    e.dwSize = sizeof(e);
    if (Process32FirstW(h,&e)) do {
        if (!_wcsicmp(e.szExeFile,image.c_str())) ids.insert(e.th32ProcessID);
    } while (Process32NextW(h,&e));
    CloseHandle(h);
    return ids;
}

template<class Table, class Read>
void ports(Read read,const std::set<DWORD>& ids,std::set<USHORT>& result,std::set<USHORT>& others) {
    DWORD size = 0;
    if (read(nullptr,&size) != ERROR_INSUFFICIENT_BUFFER) return;
    std::vector<BYTE> buffer(size);
    if (read(buffer.data(),&size) != NO_ERROR) return;
    auto table = reinterpret_cast<const Table*>(buffer.data());
    for (DWORD i=0;i<table->dwNumEntries;++i) {
        const auto& row = table->table[i];
        if (row.dwOwningPid) (ids.count(row.dwOwningPid)?result:others).insert(ntohs(static_cast<USHORT>(row.dwLocalPort)));
    }
}

std::string filter(const std::wstring& image,DWORD target=0) {
    std::string base = "inbound and !loopback and ";
    if (image.empty() && !target) return base + "(tcp.PayloadLength > 0 or udp.PayloadLength > 0)";
    auto ids = target ? std::set<DWORD>{target} : owners(image);
    if (ids.empty()) return {};
    std::set<USHORT> tcp,udp,otherTcp,otherUdp;
    auto t = [](ULONG family) {return [family](void* p,DWORD* n) {
        return GetExtendedTcpTable(p,n,FALSE,family,TCP_TABLE_OWNER_PID_CONNECTIONS,0);
    };};
    auto u = [](ULONG family) {return [family](void* p,DWORD* n) {
        return GetExtendedUdpTable(p,n,FALSE,family,UDP_TABLE_OWNER_PID,0);
    };};
    ports<MIB_TCPTABLE_OWNER_PID>(t(AF_INET),ids,tcp,otherTcp);
    ports<MIB_TCP6TABLE_OWNER_PID>(t(AF_INET6),ids,tcp,otherTcp);
    ports<MIB_UDPTABLE_OWNER_PID>(u(AF_INET),ids,udp,otherUdp);
    ports<MIB_UDP6TABLE_OWNER_PID>(u(AF_INET6),ids,udp,otherUdp);
    // Do not accidentally rate-limit another process on a shared local port.
    for (auto port:otherTcp) tcp.erase(port);
    for (auto port:otherUdp) udp.erase(port);
    std::string rules;
    auto add = [&](std::string proto,const std::set<USHORT>& list) {
        if (list.empty()) return;
        if (!rules.empty()) rules += " or ";
        rules += "(" + proto + ".PayloadLength > 0 and (";
        bool first = true;
        for (auto port:list) {
            if (!first) rules += " or ";
            rules += proto + ".DstPort == " + std::to_string(port);
            first = false;
        }
        rules += "))";
    };
    add("tcp",tcp);
    add("udp",udp);
    return rules.empty() ? "" : base + "(" + rules + ")";
}

// Carry fractional transmission time across packets. Catch up after timer jitter,
// but never bank unused bandwidth during long idle periods.
struct Pacer {
    steady_clock::time_point due = steady_clock::now();
    template<class Stopped>
    void wait(UINT bytes, LONG64 rate, Stopped stopped) {
        const auto now = steady_clock::now();
        due = std::max(due,now-milliseconds(15));
        due += nanoseconds(1000000000LL*bytes/std::clamp<LONG64>(rate,12500,1250000000));
        while (!stopped()) {
            auto left = due-steady_clock::now();
            if (left < milliseconds(1)) break;
            std::this_thread::sleep_for(std::min(duration_cast<milliseconds>(left),milliseconds(20)));
        }
    }
};

int shape(Api& api, Shared* data,HANDLE parent,const std::wstring& image,HANDLE target=nullptr,DWORD pid=0) {
    auto alive = [&] {return data->rate>0 && WaitForSingleObject(parent,0)==WAIT_TIMEOUT && (!target || WaitForSingleObject(target,0)==WAIT_TIMEOUT);};
    std::string current;
    HANDLE handle = INVALID_HANDLE_VALUE;
    std::thread pump;
    std::atomic<bool> drain(false), failed(false);
    Pacer pace;
    auto release = [&] {
        if (handle == INVALID_HANDLE_VALUE) return;
        drain = true;
        api.shutdown(handle,1);
        pump.join();
        api.close(handle);
        handle = INVALID_HANDLE_VALUE;
    };
    while (alive()) {
        auto next = filter(image,pid);
        if (next != current) {
            release();
            current = next;
            if (!current.empty()) {
                handle = api.open(current.c_str(),0,0,0);
                if (handle == INVALID_HANDLE_VALUE) return 10;
                drain = false;
                pump = std::thread([&] {
                    alignas(8) BYTE address[80]{};
                    BYTE packet[65575];
                    UINT len = 0;
                    while (api.receive(handle,packet,sizeof(packet),&len,address)) {
                        if (!drain) pace.wait(len,data->rate,[&]{return drain.load() || !data->rate;});
                        if (api.send(handle,packet,len,nullptr,address)) {
                            InterlockedExchangeAdd64(&data->total,len);
                        } else {
                            failed = true;
                            break;
                        }
                    }
                    if (!drain) failed = true;
                });
            }
        }
        InterlockedExchange(&data->status,current.empty()?2:1);
        for (int n=0;n<10 && alive() && !failed;++n) Sleep(40);
        if (failed) break;
    }
    release();
    return failed?11:0;
}
}

// Read interface counters without starting WinDivert or an elevated trace.
// Prefer hardware adapters so a VPN and its transport are not counted twice.
struct AdapterCounter { UINT64 id, bytes; };
extern "C" int ql_adapters(AdapterCounter* out, DWORD capacity) {
    MIB_IF_TABLE2* table = nullptr;
    if (GetIfTable2(&table) != NO_ERROR) return -1;
    DWORD count = 0;
    for (bool hardware : {true, false}) {
        for (DWORD i = 0; i < table->NumEntries && count < capacity; ++i) {
            const auto& row = table->Table[i];
            if (row.OperStatus != IfOperStatusUp || row.Type == IF_TYPE_SOFTWARE_LOOPBACK ||
                row.InterfaceAndOperStatusFlags.FilterInterface ||
                (hardware && !row.InterfaceAndOperStatusFlags.HardwareInterface)) continue;
            out[count++] = {row.InterfaceLuid.Value, row.InOctets};
        }
        if (count) break;
    }
    FreeMibTable(table);
    return static_cast<int>(count);
}

extern "C" void* ql_start(const wchar_t* key,const wchar_t* image,LONG64 rate,DWORD pid,UINT64 created) {
    auto s=std::make_unique<Session>();
    s->mapping=CreateFileMappingW(INVALID_HANDLE_VALUE,nullptr,PAGE_READWRITE,0,sizeof(Shared),channel(key).c_str());
    if (!s->mapping || GetLastError()==ERROR_ALREADY_EXISTS) return nullptr;
    s->data=static_cast<Shared*>(MapViewOfFile(s->mapping,FILE_MAP_ALL_ACCESS,0,0,sizeof(Shared)));
    if (!s->data) return nullptr;
    s->data->owner=GetCurrentProcessId();
    s->data->rate=rate;
    s->data->target=pid;
    s->data->created=created;
    if (wcscpy_s(s->data->image,MAX_PATH,image)) return nullptr;
    wchar_t exe[32768];
    if (!GetModuleFileNameW(nullptr,exe,32768)) return nullptr;
    std::wstring args=std::wstring(L"--limiter ")+key;
    if (rate<0) args+=L" monitor";
    SHELLEXECUTEINFOW info{};
    info.cbSize=sizeof(info);
    info.fMask=SEE_MASK_NOCLOSEPROCESS|SEE_MASK_NOASYNC;
    info.lpVerb=L"runas";
    info.lpFile=exe;
    info.lpParameters=args.c_str();
    info.nShow=SW_HIDE;
    if (!ShellExecuteExW(&info) || !info.hProcess) return nullptr;
    s->process=info.hProcess;
    return s.release();
}
extern "C" int ql_poll(Session* s,LONG64 rate,LONG64* bytes) {
    if (WaitForSingleObject(s->process,0)!=WAIT_TIMEOUT) return -1;
    InterlockedExchange64(&s->data->rate,rate);
    *bytes=InterlockedCompareExchange64(&s->data->total,0,0);
    return s->data->status;
}
extern "C" UINT64 ql_birth(DWORD pid) {
    auto h=OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION,FALSE,pid);
    if (!h) return 0;
    auto time=birth(h);
    CloseHandle(h);
    return time;
}
extern "C" int ql_rates(Session* s,Sample* out,DWORD capacity) {
    if (WaitForSingleObject(s->process,0)!=WAIT_TIMEOUT) return -1;
    auto& m=s->data->meter;
    InterlockedExchange(&m.heartbeat,GetTickCount());
    auto before=InterlockedCompareExchange(&m.generation,0,0);
    if (!before || before%2) return -2;
    auto n=std::min<DWORD>(m.count,std::min<DWORD>(capacity,MaxSamples));
    std::copy_n(m.samples,n,out);
    return before==InterlockedCompareExchange(&m.generation,0,0)?static_cast<int>(n):-2;
}
extern "C" void ql_stop(Session* s) {delete s;}
extern "C" int ql_worker(const wchar_t* key,const wchar_t* path) {
    HANDLE mapping=OpenFileMappingW(FILE_MAP_ALL_ACCESS,FALSE,channel(key).c_str());
    if (!mapping) return 2;
    auto data=static_cast<Shared*>(MapViewOfFile(mapping,FILE_MAP_ALL_ACCESS,0,0,sizeof(Shared)));
    CloseHandle(mapping);
    if (!data) return 3;
    auto image=std::wstring(data->image,MAX_PATH);
    image.resize(wcsnlen(image.c_str(),MAX_PATH));
    HANDLE parent=OpenProcess(SYNCHRONIZE,FALSE,data->owner);
    int status=4;
    if (parent && !path) {
        InterlockedExchange(&data->meter.heartbeat,GetTickCount());
        status=measure(data,parent,key);
        CloseHandle(parent);
    } else if (parent) {
        const DWORD pid=data->target;
        HANDLE target=pid?OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION|SYNCHRONIZE,FALSE,pid):nullptr;
        const bool valid=!pid || (target && data->created && birth(target)==data->created);
        auto dll=LoadLibraryExW(path,nullptr,LOAD_LIBRARY_SEARCH_SYSTEM32|LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR);
        Api api{};
        if (valid && dll && api.init(dll)) status=shape(api,data,parent,image,target,pid);
        if (target) CloseHandle(target);
        if (dll) FreeLibrary(dll);
        CloseHandle(parent);
    }
    UnmapViewOfFile(data);
    return status;
}
extern "C" void ql_test_wait(UINT bytes,LONG64 rate) {
    Pacer p;
    for (UINT n=0;n<bytes;n+=1250) p.wait(std::min(1250u,bytes-n),rate,[]{return false;});
}
