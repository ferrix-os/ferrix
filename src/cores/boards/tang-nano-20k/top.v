// Fixed translation for the dual-hart stage 8 build. No page-table unit.
module mapping(input [63:0] va,input locked,retired,input [3:0] pages,
 output [63:0] pa,output ram,image,ext, output [2:0] rights);
 wire low=va[63:24]==0 && !retired;
 wire direct=va[63:24]==40'hffff800000;
 wire mapped=direct || low;
 wire kernel=va[63:17]==(64'hffffffff80000000>>17);
 wire rom=0;
 wire port=mapped && va[23:6]==18'h80 && va[2:0]==0;
 wire info=mapped && va[23:12]==12'h018;

 assign ram=mapped && va[23:14]==1;
 assign image=kernel || (mapped && va[23:17]>=7'h7d);
 wire window=retired && va[63:14]==(64'hffffff0000000000>>14);
 wire demand=window && va[13:12]!=3 && pages[va[13:12]];
 assign ext=kernel || (mapped && va[23]) || demand;
 wire readable=ram || image || ext || info || port;
 wire writable=ram || (ext && !image) || (port && va[5:0]!=56);
 wire executable=rom || (locked && kernel);
 assign rights={executable,writable,readable};
 assign pa=demand?{50'h208,va[13],va[12]^pages[3],va[11:0]}:kernel?{47'h7f,va[16:0]}:
           (readable || rom)?{40'b0,va[23:0]}:64'hffffffffffffffff;
endmodule

module top(input clk,uart_rx,output [5:0] leds,output uart_tx,
 output sd_clk,sd_cs,sd_mosi,input sd_miso,
 output O_sdram_clk,O_sdram_cke,O_sdram_cs_n,O_sdram_ras_n,O_sdram_cas_n,O_sdram_wen_n,
 output [10:0] O_sdram_addr,output [1:0] O_sdram_ba,output [3:0] O_sdram_dqm,
`ifdef VERILATOR
 input [31:0] sense,output [31:0] driven,output drive
`else
 inout [31:0] IO_sdram_dq
`endif
 );
 reg [5:0] startup=0;
 wire reset=!startup[5];
 always @(posedge clk) if(reset) startup<=startup+1'b1;
 wire [63:0] pc,addr,wdata,pa,translation;
 wire [7:0] mask;
 wire read,fault,ram_sel,code_sel;
 reg [63:0] query;
 wire ext,done,initialized;
 wire [63:0] ext_q;
 wire locked,boot_error;
 wire [3:0] root;
 `include "build/layout.vh"
 wire user=grant ? u1 : user_mode;
 wire slot=user && !grant && root[0] && root[2];
 wire space=user && !grant && root[0] && !root[2];
 wire [3:0] bank=root[3]?4'ha:4'h9;
 wire [7:0] limit=root[1]?SHELL_RX:8'h11;
 wire app=slot && addr[63:20]==0;
 wire rx=app && addr[19:12]>=16 && addr[19:12]<limit;
 wire rw=app && ((root[1] && addr[19:12]>=limit && addr[19:12]<8'hdf) ||
                 addr[19:12]>=(root[1]?8'he0:8'hff));
 wire text_page=rx || (space && addr[63:12]==16);
 wire stack_page=space && addr[63:12]==48;
 wire anon=space && addr[63:12]==32;
 wire missing=anon && !root[1];
 wire user_rw=rw || stack_page || (anon && root[1]);
 wire [63:0] mpa;
 wire mext;
 wire [63:0] user_pa=slot?{40'd0,bank,addr[19:0]}:{52'h830,addr[11:0]} | (stack_page?64'h1000:anon?64'h2000:0);
 assign pa=user ? user_pa : mpa;
 assign ext=user ? text_page || user_rw : mext;
 wire code_locked=root[0] && (mpa[63:12]==52'h830 || (root[2] && mpa[23:20]==bank && mpa[19:12]>=16 && mpa[19:12]<limit));
 reg retired,online,turn;
 wire [63:0] pc1,addr0,addr1,w0,w1;
 wire [7:0] mask0,mask1;
 wire mem0,mem1,read0,read1,u1,f0,f1,start,ipi0,ipi1,take0,take1;
 wire [3:0] p0,p1;
 reg [63:0] timer;
 reg [31:0] tickets;
 // Round robin. Neither the owner nor its MEM registers can advance
 // during SDRAM refresh or an outstanding transaction.
 reg held,owner;
 wire grant=held ? owner : mem1 && (!mem0 || turn);
 assign addr=grant ? addr1 : addr0;
 assign wdata=grant ? w1 : w0;
 assign mask=grant ? mask1 : mask0;
 assign read=grant ? read1 : read0;
 assign fault=f0 || f1 || boot_error;
 wire [3:0] pages=grant ? p1 : p0;
 wire [2:0] permissions,access_rights,fetch_rights;
 wire user_mode;

 wire user_exec=user_mode && root[0];
 wire user_fetch=pc[63:6]==(64'hffffffff80000040>>6);
 wire fetch_error=user_exec ? (root[2] ? pc[63:20]!=0 || pc[19:12]<16 || pc[19:12]>=limit : pc[63:12]!=16) :
     !fetch_rights[2] || (user_mode && !user_fetch);
 mapping bus(addr,locked,retired,pages,mpa,ram_sel,code_sel,mext,access_rights);
 mapping lookup(query,locked,retired,p0,translation,,,,permissions);
 mapping execute(pc,locked,retired,pages,,,,,fetch_rights);
 assign O_sdram_clk=~clk;
 assign O_sdram_cke=1;
 assign O_sdram_cs_n=0;
`ifndef VERILATOR
 wire drive;
 wire [31:0] driven;
 wire [31:0] sense=IO_sdram_dq;
 assign IO_sdram_dq=drive?driven:32'bz;
`endif
 wire request=ext && (read || |mask);
 wire dram_done,dram_request;
 wire [22:0] dram_addr;
 wire [7:0] dram_mask;
 wire [63:0] dram_write;
 sdram controller(clk,reset,dram_request,dram_addr,dram_mask,dram_write,ext_q,dram_done,initialized,
     {O_sdram_ras_n,O_sdram_cas_n,O_sdram_wen_n},O_sdram_addr,O_sdram_ba,
     O_sdram_dqm,drive,driven,sense);
 wire tx_sel=pa==64'h2000;
 wire led_sel=pa==64'h2008;
 wire spi_sel=pa==64'h2010;
 wire cs_sel=pa==64'h2018;
 wire lock_sel=pa==64'h2020;
 wire query_sel=pa==64'h2028;
 wire retire_sel=pa==64'h2030;
 wire rights_sel=pa==64'h2038;
 wire info_sel=pa[63:12]==52'h18;

 wire bus_error=user ? !(user_rw || (read && text_page)) :
      (read ? !access_rights[0] : !access_rights[1] || code_locked);
 // Neither JTAG boot nor the kernel drives a card transaction.
 assign sd_cs=1;
 assign sd_mosi=1;
 assign sd_clk=0;
 // RX mailbox. Only a privileged aligned read consumes a byte.
 reg [2:0] sync=7;
 reg [7:0] sample,shift,octet;
 reg [3:0] bitno;
 reg pending,rx_error;
 wire received,started;
 wire consume=locked ? spi_sel && read && !user : received;
 always @(posedge clk) begin
   sync<={sync[1:0],uart_rx};
   if(reset || (spi_sel && mask[0])) begin
     pending<=0; rx_error<=0; bitno<=0;
   end else begin
     if(consume) pending<=0;
     if(!bitno) begin
       if(!sync[2]) begin sample<=116; bitno<=1; end
     end else if(sample!=0) sample<=sample-1'b1;
     else begin
       sample<=233;
       bitno<=bitno+1'b1;
       if(bitno==1) begin if(sync[2]) bitno<=0; end
       else if(bitno<10) shift<={sync[2],shift[7:1]};
       else begin
         if(!sync[2] || (pending && !consume)) rx_error<=1;
         octet<=shift; pending<=1; bitno<=0;
       end
     end
   end
 end
 reg [7:0] ticks;
 reg [9:0] frame;
 reg [3:0] bits;
 reg [4:0] status;
 assign leds=~{fault,status};
 assign uart_tx=frame[0];

 reg [63:0] ram[0:2047];
 reg [63:0] ram_q,info,io_q;
 reg [2:0] source;
 wire [63:0] data=source==5?ext_q:source==1?ram_q:source==3?info:io_q;
 wire fetch=pc[63:17]==(64'hffffffff80000000>>17);
 wire deny1=pc1[63:17]!=(64'hffffffff80000000>>17) || u1;
 wire fetch_req0,fetch_req1,wait0,wait1;
 wire [31:0] instruction,other;
 wire [22:0] ip0=user_exec && root[2]?{bank[2:0],pc[19:0]}:user_exec?{11'h030,pc[11:0]}:{6'h3f,pc[16:0]};
 wire [22:0] ip1={6'h3f,pc1[16:0]};
 wire [15:0] progress;
 wire [63:0] expected;
 wire [31:0] current;
 wire [2:0] phase;
 memory_front front(clk,reset,initialized,locked,boot_error,
    fetch_req0 && !fetch_error,ip0,wait0,instruction,
    fetch_req1 && !deny1,ip1,wait1,other,
    mem0 || mem1,request,pa[22:0],mask,wdata,done,
    dram_request,dram_addr,dram_mask,dram_write,dram_done,ext_q,root[0],progress,expected,pending,rx_error,octet,received,started);
 wire stall=request && !done;
 core cpu(clk,reset || !locked,instruction,data,pc,addr0,w0,mask0,read0,f0,
     !grant && bus_error,grant || stall,fetch_error,user_mode,p0,
     timer,ipi1,tickets,ipi0,start,take0,mem0,fetch_req0,wait0,root,!grant && missing,current,phase);
 core #(.HART(1)) peer(clk,reset || !online,other,data,pc1,addr1,w1,mask1,read1,f1,
     grant && bus_error,!grant || stall,deny1,u1,p1,
     timer,ipi0,tickets+{31'b0,take0},ipi1,,take1,mem1,fetch_req1,wait1,,1'b0,,);

 // Serial snapshot on a boot stall. Normal kernel traffic takes priority.
 reg [255:0] trace;
 reg [6:0] left;
 reg [25:0] idle;
 reg uploading;
 reg [24:0] retry;
 reg [2:0] hello;
 wire [7:0] prompt=hello==6 ? 8'h0a:hello==5 ? 8'h4b:hello==4 ? 8'h38:hello==3 ? 8'h21:hello==2 ? 8'h0d:8'h0a;
 wire [7:0] hexchar=trace[255:252]<10 ? 8'd48+trace[255:252] : 8'd55+trace[255:252];
 wire [7:0] digit=left==66 ? 8'd35 : left==1 ? 8'd10 : hexchar;
 integer k;
 always @(posedge clk) begin
   if(reset) begin
     held<=0; owner<=0; turn<=0; online<=0; timer<=0; tickets<=0;
   end else begin
     timer<=timer+1'b1;
     if(start && retired) online<=1;
     held<=stall;
     owner<=grant;
     if(!stall && (mem0 || mem1)) turn<=!grant;
     tickets<=tickets+{31'b0,take0}+{31'b0,take1};
   end
`include "build/info.vh"
   ram_q<=ram[pa[13:3]];
   for(k=0;k<8;k=k+1)
     if(ram_sel && mask[k]) ram[pa[13:3]][8*k+:8]<=wdata[8*k+:8];
   source<=ext?5:ram_sel?1:info_sel?3:0;
   io_q<=spi_sel?{54'd0,rx_error,pending,octet}:tx_sel?{63'b0,bits!=0}:led_sel?{59'b0,status}:
         lock_sel?{63'b0,locked}:
         rights_sel?{61'b0,permissions}:retire_sel?{63'b0,retired}:translation;
   if(reset) begin
     hello<=0; retry<=0; uploading<=0; left<=0; idle<=0; retired<=0; query<=0; status<=0; bits<=0; frame<=10'h3ff; ticks<=0;
   end else begin
     if(locked && retire_sel && mask[0] && wdata[0] && fetch) retired<=1;

     if(query_sel && &mask) query<=wdata;
     if(led_sel && mask[0]) status<=wdata[4:0];
     if(!locked && initialized && !started && !boot_error) begin
       retry<=retry+1'b1;
       if(retry==0) hello<=6;
     end
     if(started) uploading<=1;
     if(!locked || uploading || (tx_sel && mask[0])) begin idle<=0; left<=0; end
     else if(&idle) begin
       idle<=0; left<=66;
       trace<={locked,boot_error,f0,f1,wait0,phase,progress,pc[23:0],pc1[15:0],
          current,instruction,ext_q,expected};
     end else idle<=idle+1'b1;
     if(bits!=0) begin
       if(ticks==0) begin
         frame<={1'b1,frame[9:1]};
         ticks<=233; bits<=bits-1'b1;
       end else ticks<=ticks-1'b1;
     end else if(!locked && hello!=0) begin
       frame<={1'b1,prompt,1'b0}; bits<=10; ticks<=233; hello<=hello-1'b1;
     end else if(tx_sel && mask[0]) begin
       frame<={1'b1,wdata[7:0],1'b0}; bits<=10; ticks<=233;
     end else if(left!=0) begin
       frame<={1'b1,digit,1'b0}; bits<=10; ticks<=233;
       left<=left-1'b1;
       if(left!=66) trace<={trace[251:0],4'b0};
     end
   end
 end
endmodule
