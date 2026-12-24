// Directed joint requests. Inject at decoded instruction boundaries.
module arbiter_tb;
 reg clk=0;
 always #50 clk=~clk;
 top d(.clk(clk),.uart_rx(1'b1),.sd_miso(1'b1));
 integer waited;
 initial begin
   repeat(8400) @(posedge clk);
   @(negedge clk);
   // Bypass only the copier here. The pin-level boot test checks it.
   while(d.controller.state!=1) @(negedge clk);
   d.front.locked=1;
   d.online=1;
   d.retired=1;
   d.peer.state=7;
   d.cpu.state=3;
   d.cpu.i=32'h3023;
   d.cpu.result=64'hffffffff80000008;
   #1; if(!d.bus_error || d.mask || d.request) $fatal(1,"kernel write");
   d.cpu.result=64'hffff800000ff0008;
   #1; if(!d.bus_error || d.mask || d.request) $fatal(1,"alias write");
   d.cpu.result=64'hffff800000fa0000;
   #1; if(!d.bus_error || d.mask || d.request) $fatal(1,"initrd alias");
   d.cpu.pc=64'hffff800000fa0000;
   #1; if(!d.fetch_error) $fatal(1,"initrd executable");
   d.cpu.root=1;
   d.cpu.result=64'hffff800000830000;
   #1; if(!d.bus_error || d.mask || d.request) $fatal(1,"text alias");
   d.cpu.user_mode=1;
   d.cpu.result=64'h10000;
   #1; if(!d.bus_error || d.mask || d.request) $fatal(1,"user text write");
   d.cpu.result=64'h20000;
   #1; if(!d.bus_error || !d.missing || d.mask || d.request) $fatal(1,"missing");
   d.cpu.pc=64'h30000;
   #1; if(!d.fetch_error) $fatal(1,"stack executable");
   d.cpu.pc=64'hffffffff80000040;
   #1; if(!d.fetch_error) $fatal(1,"probe executable");
   d.cpu.pc=64'h10000;
   #1; if(d.fetch_error) $fatal(1,"user RX");
   d.cpu.root=5;
   d.cpu.result=64'hff000;
   #1; if(d.bus_error || d.pa!=64'h9ff000 || d.ip0!=23'h110000) $fatal(1,"parent");
   d.cpu.root=13;
   #1; if(d.bus_error || d.pa!=64'haff000 || d.ip0!=23'h210000) $fatal(1,"child");
   d.cpu.result=64'h9ff000;
   #1; if(!d.bus_error || d.mask || d.request) $fatal(1,"cross-slot store");
   d.cpu.i=32'h3003;
   #1; if(!d.bus_error || d.request) $fatal(1,"cross-slot read");
   d.cpu.i=32'h3023;
   d.cpu.root=7;
   d.cpu.result=64'h42000;
   #1; if(!d.bus_error || d.mask || d.request) $fatal(1,"shell text");
   d.cpu.result=64'h47000;
   d.cpu.pc=64'h47000;
   #1; if(!d.fetch_error || d.bus_error || d.pa!=64'h947000) $fatal(1,"shell NX");
   d.cpu.result=64'hdf000;
   #1; if(!d.bus_error || d.mask || d.request) $fatal(1,"guard");
   d.cpu.user_mode=0;
   d.cpu.result=64'hffff800000910000;
   #1; if(!d.bus_error || d.mask || d.request) $fatal(1,"shell alias");
   d.cpu.root=0;
   d.cpu.pc=64'hffffffff80000000;
   d.peer.pc=64'hffffffff80000080;
   d.cpu.state=2;
   d.peer.state=2;
   d.cpu.i=32'h7c5012f3;
   d.peer.i=32'h7c5012f3;
   repeat(2) @(negedge clk);
   if(d.tickets!==2 || d.cpu.regs[5]!==0 || d.peer.regs[5]!==1)
     $fatal(1,"simultaneous tickets");

   // Two stores. Force a refresh just before the winning request.
   d.turn=0;
   d.controller.age=300;
   d.cpu.state=3;
   d.peer.state=3;
   d.cpu.i=32'h3023;
   d.peer.i=32'h3023;
   d.cpu.result=64'hffff800000821000;
   d.peer.result=64'hffff800000005800;
   d.cpu.b=55;
   d.peer.b=66;
   waited=0;
   @(negedge clk);
   while(!d.done && waited<20) begin
     if(d.grant || !d.request || d.wdata!==55 || d.pa!==64'h821000 ||
        d.mask!==255 || d.peer.state!==3) $fatal(1,"owner changed");
     @(negedge clk);
     waited=waited+1;
   end
   if(waited<10 || waited>=20) $fatal(1,"refresh bound");
   @(negedge clk);
   if(!d.grant || d.wdata!==66 || d.cpu.state!==0) $fatal(1,"handoff");
   @(negedge clk);
   if(d.ram[768]!==66 || d.peer.state!==0) $fatal(1,"lost peer write");

   // A pending masked interrupt must wake WFI, even on the entry edge.
   d.cpu.state=2;
   d.cpu.i=32'h7c40d073;
   d.peer.state=2;
   d.peer.i=32'h10500073;
   d.peer.msie=1;
   d.peer.ie=0;
   @(negedge clk);
   if(!d.peer.sw || d.peer.state!==7) $fatal(1,"doorbell");
   @(negedge clk);
   if(d.peer.state!==0 || !d.peer.sw) $fatal(1,"lost wakeup");
   d.startup=0;
   @(negedge clk);
   if(d.online || d.retired || d.tickets!==0 || d.peer.sw || d.held)
     $fatal(1,"joint reset");
   $display("PASS sealed aliases, NX, revoked probe, simultaneous tickets, refresh, stalled ownership, WFI race, reset");
   $finish;
 end
endmodule
