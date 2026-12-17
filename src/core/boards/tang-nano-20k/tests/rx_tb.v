// UART pin through the privileged mailbox. Hold the CPU in boot while
// supplying bytes. A missed read or missing stop bit must poison the packet.
module rx_tb;
 reg clk=0,rx=1;
 always #5 clk=~clk;
 top d(.clk(clk),.sd_miso(1'b1),.uart_rx(rx));
 task send_byte(input [7:0] value,input good);
   integer i;
   begin
     rx=0;
     repeat(234) @(negedge clk);
     for(i=0;i<8;i=i+1) begin
       rx=value[i];
       repeat(234) @(negedge clk);
     end
     rx=good;
     repeat(234) @(negedge clk);
     rx=1;
   end
 endtask
 initial begin
   repeat(50) @(negedge clk);
   force d.locked=1;
   send_byte(8'ha5,1);
   if(d.pending!==1 || d.rx_error!==0 || d.octet!==8'ha5) $fatal(1,"RX byte");
   send_byte(8'h5a,1);
   if(d.rx_error!==1) $fatal(1,"missed overrun");
   force d.spi_sel=1;
   force d.mask=8'hff;
   repeat(2) @(negedge clk);
   release d.mask;
   release d.spi_sel;
   if(d.pending!==0 || d.rx_error!==0) $fatal(1,"mailbox reset");
   send_byte(8'hff,0);
   if(d.rx_error!==1) $fatal(1,"missed bad stop");
   $display("PASS UART decode, overrun, reset, invalid stop");
   $finish;
 end
endmodule
