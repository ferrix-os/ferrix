#include "Vtop.h"
#include "Vtop___024root.h"
#include <cassert>
#include <deque>
#include <fstream>
#include <iostream>
#include <string>
#include <vector>
#include <algorithm>
using namespace std;
string mode;
// Pin-level two-beat SDR model, including byte masks, CAS delay and refresh.
bool damaged=false;
void memory(Vtop &d,int cycle) {
    static vector<uint32_t> cells(1<<21);
    if((mode=="digest" || mode=="padding") && !damaged && d.rootp->top__DOT__locked){
       cells.at((mode=="digest"?0x7a0800:0x7dfffc)/4)^=1; damaged=true;
    }
    if(mode=="badelf" && !damaged && d.rootp->top__DOT__locked) {
        auto *p=reinterpret_cast<unsigned char*>(cells.data())+0x7e0000;
        for(int i=0;i<131072-24;++i) {
            if(p[i]==127 && p[i+1]=='E' && p[i+2]=='L' && p[i+3]=='F' && p[i+18]==243) {
                p[i+18]=62;
                damaged=true;
                break;
            }
        }
        assert(damaged);
    }
    static int base=0,rd=-1,wr=-1,last=0,active=-1,refreshes=0;
    static bool ready=false;
    int cmd=d.O_sdram_ras_n*4+d.O_sdram_cas_n*2+d.O_sdram_wen_n;
    if(cycle<40) return;
    if(cmd==1) {assert(active<0);last=cycle;refreshes++;}
    if(cmd==0) {assert(cycle>8192 && refreshes==8 && d.O_sdram_addr==33);ready=true;}
    if(ready) assert(cycle-last<=320);
    if(cmd==3) {
        assert(ready && active<0);
        active=cycle;
        base=(d.O_sdram_ba<<19)|(d.O_sdram_addr<<8);
    }
    if(cmd==4 || cmd==5) {
        assert(active>=0 && cycle-active>=2 && (d.O_sdram_addr&1025)==1024);
        base|=d.O_sdram_addr&255;
        if(mode=="alias") base&=~(1<<19);
        if(cmd==4) wr=cycle;
        // Schedule the first beat for the second rising CPU edge after
        // READ. The model updates sense after eval, before the next edge.
        else rd=cycle+1;
    }
    if(wr>=0) {
        assert(d.drive && cycle-wr<=1);
        auto &v=cells.at(base+cycle-wr);
        for(int i=0;i<4;i++) if(!(d.O_sdram_dqm&(1<<i))){
            unsigned mask=255u<<(i*8);
            v=(v&~mask)|(d.driven&mask);
        }
        if(cycle==wr+1) wr=active=-1;
    } else assert(!d.drive);
    d.sense=0;
    if(rd>=0 && cycle>=rd) {
        d.sense=cells.at(base+cycle-rd)^(mode=="corrupt");
        if(cycle==rd+1) rd=active=-1;
    }
}
int main(int argc,char** argv) {
    mode=argv[1];
    Vtop d;
    d.sd_miso=1;
    int countdown=0,uart=0,nbits=0;
    int conflicts=0;
    bool injected=false,hello=false;
    int fills=0, user=0,checked=0;
    bool counted=false;
    ifstream boot("build/boot.packet",ios::binary);
    vector<unsigned char> firmware((istreambuf_iterator<char>(boot)),{});
    if(mode=="badsize") firmware[2]^=1;
    if(mode=="badcrc") firmware[4]^=1;
    auto symbol=[](const string& name){
        ifstream dump("build/kernel.asm");
        string row;
        while(getline(dump,row)) if(row.find(" <"+name+">:")!=string::npos)
            return stoull(row,nullptr,16);
        throw runtime_error("missing kernel symbol "+name);
    };
    auto worker=symbol("worker"),spinner=symbol("spinner"),claim=symbol("claim_pair");
    size_t bp=0;
    string line;
    assert(firmware.size()==393224);
    if(mode=="short") firmware.resize(300);
    d.uart_rx=1;
    for(int cycle=0;cycle<1450000000;cycle++) {
        auto& r=*d.rootp;
        // Accelerate the UART between bytes. Pin timing is tested independently.
        if(cycle>27000 && cycle%40==0 && bp<firmware.size()){
           assert(!r.top__DOT__pending);
           r.top__DOT__octet=firmware.at(bp++);r.top__DOT__pending=1;
        }
        if(cycle>32) assert(d.sd_cs && !d.sd_clk);
        auto &ram=r.top__DOT__ram;
        if(!r.top__DOT__locked && r.top__DOT__dram_done && !r.top__DOT__dram_mask && mode!="corrupt") {
            unsigned off=r.top__DOT__dram_addr-0x7a0000;
            assert(off==checked);
            for(unsigned k=0;k<8;k++) assert(firmware.at(8+off+k)==((r.top__DOT__ext_q>>(8*k))&255));
            checked+=8;
        }
        if(r.top__DOT__locked) assert(checked==393216);
        if(r.top__DOT__front__DOT__refill && r.top__DOT__dram_done) ++fills;
        if(r.top__DOT__locked && r.top__DOT__dram_request && r.top__DOT__dram_addr>=0x7a0000)
            assert(r.top__DOT__dram_mask==0);
        if(r.top__DOT__cpu__DOT__root && r.top__DOT__cpu__DOT__user_mode) {
            ++user;
            if(!injected && r.top__DOT__cpu__DOT__state==0){
                if(mode=="nx"){ r.top__DOT__cpu__DOT__pc=0x30000; injected=true; }
                if(mode=="nofault"){r.top__DOT__cpu__DOT__root=3; injected=true;}
            }
        }
        if(r.top__DOT__online) {
            if(r.top__DOT__mem0 && r.top__DOT__mem1) ++conflicts;
            if(r.top__DOT__tickets>50000 && !injected) {
                auto pc=r.top__DOT__cpu__DOT__pc;
                auto &regs=r.top__DOT__cpu__DOT__regs;
                if(mode=="duplicate" && pc==claim+4 && regs[10]>=50010 &&
                   r.top__DOT__cpu__DOT__state==0) {regs[10]=50000;injected=true;}
                if(mode=="restore" && pc==worker+16) {regs[8]^=1;injected=true;}
                if(mode=="wake" && pc==worker+32 && regs[10]==3 &&
                   r.top__DOT__cpu__DOT__state==0) {regs[10]=1;injected=true;}
            }
            if(mode=="timer" && r.top__DOT__tickets>=50500 &&
               r.top__DOT__cpu__DOT__pc>=spinner &&
               r.top__DOT__cpu__DOT__pc<claim) {
                r.top__DOT__cpu__DOT__mtie=0; injected=true;
            }
            if(mode=="drop" && r.top__DOT__peer__DOT__sw) {
                r.top__DOT__peer__DOT__sw=0; injected=true;
            }
            if(mode=="stale" && r.top__DOT__peer__DOT__pages==9) {
                r.top__DOT__peer__DOT__pages=1; injected=true;
            }
            if(mode=="early" && ram[960]==121) {
                ram[964]=0; injected=true;
            }
        }
        d.clk=0; d.eval();
        static int held=0;
        static uint64_t address=0,value=0;
        static unsigned lanes=0;
        if(r.top__DOT__request) {
            if(!held) {address=r.top__DOT__addr;value=r.top__DOT__wdata;lanes=r.top__DOT__mask;}
            assert(address==r.top__DOT__addr && lanes==r.top__DOT__mask && value==r.top__DOT__wdata);
            assert(++held<=40);
            if(r.top__DOT__done) held=0;
        } else assert(!held);
        d.clk=1;d.eval();
        memory(d,cycle);
        if(cycle>8300 && !(d.leds&32)) {
            if((mode=="corrupt" || mode=="short" || mode=="badsize" || mode=="badcrc") && r.top__DOT__boot_error && !r.top__DOT__locked && !fills) {
                cout<<"PASS corrupt image rejected before first fetch"<<endl; return 0;
            }
            cerr<<"fault "<<hex<<r.top__DOT__pc<<" "<<r.top__DOT__pc1<<endl;
            return 1;
        }
        if(cycle%10000000==0) cerr<<mode<<" cycle "<<dec<<cycle<<" PCs "<<hex<<r.top__DOT__pc<<" "<<r.top__DOT__pc1<<dec<<endl;
        if(cycle<40) continue;
        if(!countdown) {
            if(!d.uart_tx) {countdown=351;nbits=uart=0;}
        } else if(!--countdown) {
            if(nbits<8) {uart|=d.uart_tx<<nbits++;countdown=234;}
            else {
                if(!d.uart_tx) return 1;
                line+=char(uart);
                if(uart=='\n') {
                    cout<<mode<<" "<<cycle<<" "<<line<<flush;

                    if(line.find("Ticket lock:")==0) {
                        assert(ram[971]==50000 && r.top__DOT__tickets==50000);
                        counted=true;
                    }
                    if(line=="hello from RV64 U-mode\n") hello=true;
                    if(mode=="earlyboot" && line.find("KernelEntry BootInfo")==0) return 0;
                    if(line.find("boot failed")==0 || line.find("FERRIX-BOOT-OK")!=string::npos) {
                        cout<<mode<<" conflicts "<<conflicts<<" PC "<<hex<<r.top__DOT__pc1<<endl;
                        if(mode=="ok") {
                           cout<<"fills "<<dec<<fills<<" U cycles "<<user<<endl;
                           assert(hello && user && fills>100 && conflicts && counted && r.top__DOT__tickets==50502);
                        }
                        else assert(injected || damaged);
                        return line==string(argv[2])+"\r\n"?0:1;
                    }
                    line.clear();
                }
            }
        }
    }
    cerr<<"timeout "<<hex<<d.rootp->top__DOT__pc<<" "<<d.rootp->top__DOT__pc1<<endl;
    return 1;
}
