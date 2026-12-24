module cache_tb;
 reg clk=0, reset=1, drop=0, fill=0;
 reg [22:0] pc=23'h7f0000,line;
 reg [63:0] value;
 wire miss;
 wire [31:0] insn;
 always #5 clk=~clk;
 icache c(clk,reset,drop,pc,fill,line,value,miss,insn);
 initial begin
   @(negedge clk); reset=0;
   if(!miss) $fatal(1,"cold hit");
   line=pc; value=64'h2222222211111111; fill=1;
   @(negedge clk); fill=0;
   @(negedge clk);
   if(miss || insn!==32'h11111111) $fatal(1,"first word");
   pc=pc+4;
   @(negedge clk);
   if(miss || insn!==32'h22222222) $fatal(1,"second word");
   pc=pc+4;
   @(negedge clk);
   if(!miss) $fatal(1,"next line");
   // Same index, distinct physical page. A late kernel fill cannot
   // satisfy a redirected user fetch.
   pc=23'h030000; fill=1;
   @(negedge clk);
   if(!miss) $fatal(1,"tag collision");
   line=pc; value=64'h33333333;
   @(negedge clk); fill=0;
   @(negedge clk);
   if(miss || insn!==32'h33333333) $fatal(1,"replacement");
   drop=1; fill=1;
   @(negedge clk);
   if(!miss) $fatal(1,"invalidation lost");
   $display("PASS cold miss, word boundary, conflict, late fill, invalidation");
   $finish;
 end
endmodule
