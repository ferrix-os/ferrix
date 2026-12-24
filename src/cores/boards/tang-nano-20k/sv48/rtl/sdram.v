// 27 MHz SDR SDRAM, 2K rows x 4 banks x 256 columns x 32 bits.
// Commands and data launch on clk rising, the chip samples on clk falling.
// CAS 2 and aligned two-word sequential bursts with auto-precharge.
module sdram(input clk,reset,request,input [22:0] addr,input [7:0] mask,
 input [63:0] wdata,output reg [63:0] rdata,output done,output initialized,
 output reg [2:0] cmd,output reg [10:0] rowcol,output reg [1:0] bank,
 output reg [3:0] dqm,output reg drive,output reg [31:0] dqout,input [31:0] dqin);
 localparam NOP=3'b111, PRE=3'b010, REF=3'b001, MODE=3'b000,
            ACT=3'b011, WRITE=3'b100, READ=3'b101;
 localparam POWER=0, IDLE=1, REFRESH=2, ACCESS=3, COMPLETE=4;
 reg [2:0] state;
 reg [13:0] count;
 reg [8:0] age;
 assign done=state==COMPLETE;
 assign initialized=state!=POWER;
 always @(posedge clk) begin
   cmd<=NOP;
   drive<=0;
   dqm<=0;
   if(reset) begin
     state<=POWER; count<=0; age<=0; bank<=0; rowcol<=0; dqout<=0;
   end else begin
     if(initialized) age<=age+1'b1;
     case(state)
       POWER: begin
         count<=count+1'b1;
         case(count)
           8192: begin cmd<=PRE; rowcol<=11'h400; end
           8196,8200,8204,8208,8212,8216,8220,8224: cmd<=REF;
           8228: begin cmd<=MODE; rowcol<=11'h021; end
           8232: begin state<=IDLE; count<=0; end
         endcase
       end
       IDLE: begin
         count<=0;
         if(age>=300) begin
           cmd<=REF; age<=0; state<=REFRESH;
         end else if(request) begin
           bank<=addr[22:21]; rowcol<=addr[20:10]; cmd<=ACT; state<=ACCESS;
         end
       end
       REFRESH: begin
         if(count==3) state<=IDLE;
         count<=count+1'b1;
       end
       ACCESS: begin
         count<=count+1'b1;
         // Board trace: CAS 2, first beat at count 3, second at 4.
         case(count)
           1: begin
             rowcol<={3'b100,addr[9:3],1'b0};
             cmd<=|mask ? WRITE : READ;
             if(|mask) begin drive<=1; dqout<=wdata[31:0]; dqm<=~mask[3:0]; end
           end
           2: if(|mask) begin drive<=1; dqout<=wdata[63:32]; dqm<=~mask[7:4]; end
           3: if(!(|mask)) rdata[31:0]<=dqin;
           4: if(!(|mask)) rdata[63:32]<=dqin;
           7: state<=COMPLETE;
         endcase
       end
       COMPLETE: state<=IDLE;
       default: state<=POWER;
     endcase
   end
 end
endmodule
