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
 assign O_sdram_clk=~clk;
 assign O_sdram_cke=1;
 assign O_sdram_cs_n=0;
`ifndef VERILATOR
 wire drive;
 wire [31:0] driven;
 wire [31:0] sense=IO_sdram_dq;
 assign IO_sdram_dq=drive?driven:32'bz;
`endif
assign sd_cs=1; assign sd_clk=0; assign sd_mosi=1;
wire initialized,done;
wire [63:0] q;
reg [22:0] addr;
reg [63:0] data;
reg req,wr;
sdram controller(clk,reset,req,addr,{8{wr}},data,q,done,initialized,
 {O_sdram_ras_n,O_sdram_cas_n,O_sdram_wen_n},O_sdram_addr,O_sdram_ba,
 O_sdram_dqm,drive,driven,sense);
reg [2:0] sync=7;
reg [7:0] shift;
reg [5:0] sample;
reg [3:0] bitno;
wire rx=bitno==10 && sample==0;
always @(posedge clk) begin
 sync<={sync[1:0],uart_rx};
 if(reset) bitno<=0;
 else if(bitno==0) begin if(!sync[2]) begin sample<=14;bitno<=1;end end
 else if(sample!=0) sample<=sample-1;
 else begin
  sample<=28;
  if(bitno==10 || (bitno==1 && sync[2])) bitno<=0;
  else begin bitno<=bitno+1; if(bitno>1) shift<={sync[2],shift[7:1]};end
 end
end
reg [9:0] frame;
reg [3:0] bits;
reg [5:0] ticks;
assign uart_tx=frame[0];
reg run,failed,header;
reg [63:0] packet;
reg [2:0] n;
reg [20:0] length;
reg [31:0] crc,expected;
function [31:0] update;
 input [31:0] c;
 input [7:0] d;
 integer j;
 begin
  update=c^{24'b0,d};
  for(j=0;j<8;j=j+1) update=(update>>1)^(update[0]?32'hedb88320:0);
 end
endfunction
wire [292:0] outs;
reg [239:0] sr;
wire rst=reset || !run;
reg [63:0] timer,deadline;
wire cmp=outs[200:169]==32'h10000008 && outs[168] && outs[274:267]==8'hff;
reg [63:0] stamp;
wire read_time=outs[200:169]==32'h10000008 && !outs[168] && outs[266:265]==3;
wire alarm=timer>=deadline;
reg [3:0] state;
reg [2:0] beat,wbeat;
reg ioack,ioerr,wack,bad;
localparam IDLE=0,IFETCH=1,ILO=2,IHI=3,DREAD=4,DRSP=5,DWRITE=6;
wire io=outs[200:169]==32'h10000000 && outs[168] && outs[267];
assign leds=~{failed,run,header,initialized,state[1:0]};
always @* begin
 sr=0;
 sr[102]=run && state==IDLE;
 sr[35]=sr[102] && !outs[69];
 sr[0]=sr[35] && !outs[35];
 sr[1]=state==ILO || state==IHI;
 sr[33:2]=state==ILO?q[31:0]:q[63:32];
 sr[34]=bad;
 sr[36]=state==DRSP;
 sr[100:37]=q;
 sr[101]=bad;
 sr[103]=wack;
 sr[104]=bad;
 sr[168:105]=timer; sr[169]=alarm;
 sr[173]=run && bits==0;
 sr[174]=ioack;
 sr[175]=ioerr; sr[239:176]=stamp;
end
always @(posedge clk) begin
 if(reset) begin
  run<=0;failed<=0;header<=0;n<=0;addr<=0;req<=0;wr<=0;crc<=-1;
  deadline<=-1;timer<=0;state<=IDLE;bits<=0;frame<=-1;ioack<=0;wack<=0;wbeat<=0;bad<=0;
 end else if(!run) begin
  if(rx && initialized && !failed) begin
   if(!sync[2] || req) failed<=1;
   packet<={shift,packet[63:8]};n<=n+1;
   if(header) crc<=update(crc,shift);
   if(n==7) begin
    if(!header) begin
     header<=1;length<=packet[28:8];expected<={shift,packet[63:40]};
     if(packet[39:29]!=0 || packet[28:8]==0 || packet[28:8]>1048576) failed<=1;
    end else begin
     data<={shift,packet[63:8]};wr<=1;req<=1;
    end
   end
  end
  if(done) begin
   req<=0;wr<=0;addr<=addr+8;
   if(length==1) begin
    if(~crc==expected && !failed && !rx) run<=1;
    else failed<=1;
   end
   length<=length-1;
  end
 end else begin
  timer<=timer+1; ioack<=0;wack<=0;
  if(bits!=0) begin
   if(ticks==0) begin frame<={1'b1,frame[9:1]};bits<=bits-1;ticks<=28;end
   else ticks<=ticks-1;
  end else if(outs[167]) begin
   ioack<=1;ioerr<=!(io || cmp || read_time); if(read_time) stamp<=timer; if(cmp) deadline<=outs[264:201];
   if(io) begin frame<={1'b1,outs[208:201],1'b0};bits<=10;ticks<=28;end
  end
  case(state)
   IDLE: begin
    beat<=0;
    if(outs[69]) begin
     bad<=outs[102:94]!=9'h100;
     addr<={outs[93:77],wbeat,3'b0};data<=outs[166:103];
     wr<=1;req<=outs[102:94]==9'h100;state<=DWRITE;
     wbeat<=wbeat+1;
    end else if(outs[35]) begin
     bad<=outs[67:59]!=9'h100;addr<=outs[58:36];
     req<=outs[67:59]==9'h100;state<=DREAD;
    end else if(outs[0]) begin
     bad<=outs[32:24]!=9'h100;addr<=outs[23:1];
     req<=outs[32:24]==9'h100;state<=IFETCH;
    end
   end
   DWRITE: if(done || bad) begin req<=0;wr<=0;wack<=wbeat==0;state<=IDLE;end
   IFETCH: if(done || bad) begin req<=0;state<=ILO;end
   DREAD: if(done || bad) begin req<=0;state<=DRSP;end
   ILO: if(outs[34]) state<=IHI;
   IHI,DRSP: if(state==IHI?outs[34]:outs[68]) begin
    if(beat==7) state<=IDLE;
    else begin beat<=beat+1;addr<=addr+8;req<=!bad;state<=state==IHI?IFETCH:DREAD;end
   end
  endcase
 end
end
  VexiiRiscv u (
    .FetchL1Plugin_logic_bus_cmd_valid(outs[0:0]),
    .FetchL1Plugin_logic_bus_cmd_ready(sr[0:0]),
    .FetchL1Plugin_logic_bus_cmd_payload_address(outs[32:1]),
    .FetchL1Plugin_logic_bus_cmd_payload_io(outs[33:33]),
    .FetchL1Plugin_logic_bus_rsp_valid(sr[1:1]),
    .FetchL1Plugin_logic_bus_rsp_ready(outs[34:34]),
    .FetchL1Plugin_logic_bus_rsp_payload_data(sr[33:2]),
    .FetchL1Plugin_logic_bus_rsp_payload_error(sr[34:34]),
    .LsuL1Plugin_logic_bus_read_cmd_valid(outs[35:35]),
    .LsuL1Plugin_logic_bus_read_cmd_ready(sr[35:35]),
    .LsuL1Plugin_logic_bus_read_cmd_payload_address(outs[67:36]),
    .LsuL1Plugin_logic_bus_read_rsp_valid(sr[36:36]),
    .LsuL1Plugin_logic_bus_read_rsp_ready(outs[68:68]),
    .LsuL1Plugin_logic_bus_read_rsp_payload_data(sr[100:37]),
    .LsuL1Plugin_logic_bus_read_rsp_payload_error(sr[101:101]),
    .LsuL1Plugin_logic_bus_write_cmd_valid(outs[69:69]),
    .LsuL1Plugin_logic_bus_write_cmd_ready(sr[102:102]),
    .LsuL1Plugin_logic_bus_write_cmd_payload_last(outs[70:70]),
    .LsuL1Plugin_logic_bus_write_cmd_payload_fragment_address(outs[102:71]),
    .LsuL1Plugin_logic_bus_write_cmd_payload_fragment_data(outs[166:103]),
    .LsuL1Plugin_logic_bus_write_rsp_valid(sr[103:103]),
    .LsuL1Plugin_logic_bus_write_rsp_payload_error(sr[104:104]),
    .PrivilegedPlugin_logic_rdtime(sr[168:105]),
    .PrivilegedPlugin_logic_harts_0_int_m_timer(sr[169:169]),
    .PrivilegedPlugin_logic_harts_0_int_m_software(sr[170:170]),
    .PrivilegedPlugin_logic_harts_0_int_m_external(sr[171:171]),
    .PrivilegedPlugin_logic_harts_0_int_s_external(sr[172:172]),
    .LsuPlugin_logic_bus_cmd_valid(outs[167:167]),
    .LsuPlugin_logic_bus_cmd_ready(sr[173:173]),
    .LsuPlugin_logic_bus_cmd_payload_write(outs[168:168]),
    .LsuPlugin_logic_bus_cmd_payload_address(outs[200:169]),
    .LsuPlugin_logic_bus_cmd_payload_data(outs[264:201]),
    .LsuPlugin_logic_bus_cmd_payload_size(outs[266:265]),
    .LsuPlugin_logic_bus_cmd_payload_mask(outs[274:267]),
    .LsuPlugin_logic_bus_cmd_payload_io(outs[275:275]),
    .LsuPlugin_logic_bus_cmd_payload_fromHart(outs[276:276]),
    .LsuPlugin_logic_bus_cmd_payload_uopId(outs[292:277]),
    .LsuPlugin_logic_bus_rsp_valid(sr[174:174]),
    .LsuPlugin_logic_bus_rsp_payload_error(sr[175:175]),
    .LsuPlugin_logic_bus_rsp_payload_data(sr[239:176]),
    .clk(clk),
    .reset(rst)
  );
endmodule
