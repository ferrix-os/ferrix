// Both harts see only SDRAM-backed instructions. Tags are physical.
// Each refill belongs to its latched line, even if an interrupt redirects
// the hart while it waits. Permission checks run independently on every PC.
module icache(input clk,reset,invalidate,input [22:0] pc,input fill,
 input [22:0] line,input [63:0] value,output miss,output [31:0] insn);
 reg [63:0] words[0:127];
 reg [12:0] tags[0:127];
 reg [127:0] valid;
 // Asynchronous LUT RAM read. Avoid the GW2AR block RAM port
 // collision observed on the very first refill of the reset vector.
 wire [6:0] idx=pc[9:3];
 wire [63:0] q=words[idx];
 assign miss=!valid[idx] || tags[idx]!=pc[22:10];
 assign insn=pc[2]?q[63:32]:q[31:0];
 always @(posedge clk) begin

   if(reset || invalidate) valid<=0;
   else if(fill) begin
     words[line[9:3]]<=value;
     tags[line[9:3]]<=line[22:10];
     valid[line[9:3]]<=1;
   end
 end
endmodule

module memory_front(input clk,reset,initialized,output reg locked,failed,
 input ask0,input [22:0] pc0,output miss0,output [31:0] insn0,
 input ask1,input [22:0] pc1,output miss1,output [31:0] insn1,
 input busy,request,input [22:0] addr,input [7:0] mask,input [63:0] wdata,output done,
 output dram_req,output [22:0] dram_addr,output [7:0] dram_mask,output [63:0] dram_data,
 input complete,input [63:0] data,input user_root,output [15:0] progress,output [63:0] expected,
 input pending,rx_error,input [7:0] octet,output consume,output reg started);
 // Trusted host sends little-endian length and CRC32 followed by 256 KiB initrd and 128 KiB kernel.
 // Read the entire bank back in address order before releasing the harts.
 reg [15:0] pos;
 wire last_word=pos==16'hbfff;
 reg check,prepared,header;
 reg [63:0] payload,verify;
 reg [2:0] lane;
 reg [6:0] remaining;
 reg [31:0] crc,want;
 reg [26:0] timeout_count;
 assign consume=!locked && initialized && !prepared && !check && !failed && pending;
 wire [63:0] incoming={octet,payload[63:8]};
 wire [31:0] next_crc=(crc>>1)^((crc[0]^verify[0])?32'hedb88320:32'b0);
 reg refill,owner,turn,old_root;
 reg [22:0] line;
 wire need0=ask0 && miss0;
 wire need1=ask1 && miss1;
 wire choose=need1 && (!need0 || turn);
 assign progress=pos;
 assign expected=payload;
 wire invalidate=user_root!=old_root;
 icache c0(clk,reset,invalidate,pc0,refill && !owner && complete,line,data,miss0,insn0);
 icache c1(clk,reset,1'b0,pc1,refill && owner && complete,line,data,miss1,insn1);
 assign done=locked && !refill && complete;
 assign dram_req=!locked ? initialized && prepared && !failed : refill || request;
 assign dram_addr=!locked ? (23'h7a0000+{4'b0,pos,3'b0}) : refill ? line : addr;
 assign dram_mask=!locked ? (check?8'h00:8'hff) : refill ? 0 : mask;
 assign dram_data=locked ? wdata : payload;
 always @(posedge clk) begin
   if(reset) begin
     started<=0; timeout_count<=0; lane<=0; header<=1; remaining<=0; crc<=32'hffffffff; payload<=0;
     locked<=0; failed<=0; check<=0; prepared<=0; pos<=0;
     turn<=0; refill<=0; owner<=0; line<=0; old_root<=0;
   end else if(!locked) begin
     if(rx_error || (started && &timeout_count)) failed<=1;
     else if(!failed) begin
       if(started) timeout_count<=timeout_count+1'b1;
       if(consume) begin
         started<=1;
         timeout_count<=0;
         payload<=incoming;
         lane<=lane+1'b1;
         if(&lane) begin
           if(header) begin
             if(incoming[31:0]!=393216) failed<=1;
             want<=incoming[63:32];
             header<=0;
           end else prepared<=1;
         end
       end
       if(check && pending) failed<=1;
       if(complete) begin
         prepared<=0;
         if(check) begin verify<=data; remaining<=64; end
         else if(last_word) begin check<=1; pos<=0; end
         else pos<=pos+1'b1;
       end else if(check && !prepared) begin
         if(remaining==0) prepared<=1;
         else begin
           verify<=verify>>1;
           crc<=next_crc;
           remaining<=remaining-1'b1;
           if(remaining==1) begin
             if(last_word) begin
               if(~next_crc!=want || pending) failed<=1;
               else locked<=1;
             end else pos<=pos+1'b1;
           end
         end
       end
     end
   end else begin
     old_root<=user_root;
     if(refill) begin
       if(complete) refill<=0;
     end else if(!busy && (need0 || need1)) begin
       owner<=choose; turn<=!choose; refill<=1;
       line<=choose ? {pc1[22:3],3'b0} : {pc0[22:3],3'b0};
     end
   end
 end
endmodule
