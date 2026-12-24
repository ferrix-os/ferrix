// RV64I hart with direct machine traps and an isolated U probe.
module core #(parameter HART=0)(input clk, reset, input [31:0] insn, input [63:0] rdata,
 output reg [63:0] pc, output [63:0] addr, wdata,
 output [7:0] mask, output read, output fault, input bus_error
,input wait_mem,fetch_error, output reg user_mode, output reg [3:0] pages,
 input [63:0] timer, input ipi, input [31:0] ticket,
 output send_ipi,launch,take_ticket,mem,output fetching,input fetch_wait,output reg [3:0] root,input demand_fault,output [31:0] current,output [2:0] phase
);
 localparam FETCH=0, DECODE=1, EXEC=2, MEM=3, LOAD=4, WB=5, STOP=6,SLEEP=7;
 reg [2:0] state;
 reg [63:0] regs[0:31];
 reg [63:0] a,b,result;
 reg [31:0] i;
 assign current=i;
 assign phase=state;
 wire [6:0] op=i[6:0];
 wire [2:0] f=i[14:12];
 wire [4:0] rd=i[11:7];
 wire [63:0] imm={{52{i[31]}},i[31:20]};
 wire [63:0] upper={{32{i[31]}},i[31:12],12'b0};
 wire [63:0] simm={{52{i[31]}},i[31:25],i[11:7]};
 wire [63:0] branch={{51{i[31]}},i[31],i[7],i[30:25],i[11:8],1'b0};
 wire [63:0] jump={{43{i[31]}},i[31],i[19:12],i[20],i[30:21],1'b0};
 wire [63:0] rhs=op[5]?b:imm;
 wire word=op[3];
 wire [5:0] sh={rhs[5]&~word,rhs[4:0]};
 wire [63:0] right_src=word?{{32{a[31]&i[30]}},a[31:0]}:a;
 wire signed [64:0] shift_src={right_src[63]&i[30],right_src};
 reg [63:0] alu;
 reg take,illegal;
 always @* begin
   illegal=word && f!=0 && f!=1 && f!=5;
   if(op[5]) begin
     if(i[31:25]!=0 && !(i[31:25]==7'h20 && (f==0 || f==5))) illegal=1;
   end else if(f==1 || f==5) begin
     if((word && i[25]) || i[31] || |i[29:26] || (f==1 && i[30])) illegal=1;
   end
   case(f)
     0: alu=(op[5] && i[30])?a-rhs:a+rhs;
     1: alu=a<<sh;
     2: alu={63'b0,$signed(a)<$signed(rhs)};
     3: alu={63'b0,a<rhs};
     4: alu=a^rhs;
     5: alu=shift_src>>>sh;
     6: alu=a|rhs;
     7: alu=a&rhs;
   endcase
   case(f[2:1])
     0: take=a==b;
     2: take=$signed(a)<$signed(b);
     default: take=a<b;
   endcase
   take=take^f[0];
 end
 assign addr=result;
 wire [5:0] offset={addr[2:0],3'b0};
 wire [7:0] lanes=f[1:0]==0?8'h01:f[1:0]==1?8'h03:f[1:0]==2?8'h0f:8'hff;
 wire aligned=(addr[2:0] & {lanes[7],lanes[3],lanes[1]})==0;
 assign read=state==MEM && op==7'h03 && aligned;
 assign mask=state==MEM && op==7'h23 && aligned && !bus_error ? lanes<<addr[2:0]:0;
 assign wdata=b<<offset;
 assign fault=state==STOP;
 wire [63:0] data=rdata>>offset;
 reg [63:0] deadline,vector,scratch,epc,cause,tval;
 reg ie,pie,prev_m,sw,msie,mtie,handling;
 wire pending=timer>=deadline;
 wire irq_s=msie && sw;
 wire irq_t=mtie && pending;
 wire [11:0] csr=i[31:20];
 reg [63:0] old;
 reg valid;
 always @* begin
   valid=1;
   case(csr)
     12'h300: old={51'b0,prev_m,prev_m,3'b0,pie,3'b0,ie,3'b0};
     12'h304: old={56'b0,mtie,3'b0,msie,3'b0};
     12'h305: old=vector;
     12'h340: old=scratch;
     12'h341: old=epc;
     12'h342: old=cause;
     12'h343: old=tval;
     12'h344: old={56'b0,pending,3'b0,sw,3'b0};
     12'hc01: old=timer;
     12'h7c0: old=deadline;
     12'h7c1: old={63'b0,sw};
     12'h7c2: old={60'b0,pages};
     12'hf14: old=HART;
     12'h7c3,12'h7c4: old=0;
     12'h7c6: old={60'b0,root};
     12'h7c5: old={32'b0,ticket};
     default: begin old=0;valid=0;end
   endcase
 end
 wire [63:0] arg=f[2]?{59'b0,i[19:15]}:a;
 wire [63:0] updated=f[1]?(f[0]?old & ~arg:old | arg):arg;
 wire modify=!f[1] || i[19:15]!=0;

 assign mem=state==MEM;
 assign fetching=state==FETCH && !reset;
 // Doorbells and fetch-increment occur once, on an authorized CSR write.
 wire pulse=!reset && state==EXEC && op==7'h73 && !user_mode && f[1:0]!=0 && modify;
 assign launch=pulse && csr==12'h7c3 && updated[0] && HART==0;
 assign send_ipi=pulse && csr==12'h7c4 && updated[0];
 assign take_ticket=pulse && csr==12'h7c5;

 task trap(input [63:0] why,at_pc,value);
 begin
   if(handling || vector==0) state<=STOP;
   else begin
     handling<=1; epc<=at_pc; cause<=why; tval<=value;
     prev_m<=!user_mode; pie<=ie; ie<=0; user_mode<=0;
     pc<=vector; state<=FETCH;
   end
 end
 endtask
 task bad;
 begin trap(2,pc,{32'b0,i}); end
 endtask
 wire [63:0] target=op==7'h67 ?((a+imm)&~64'd1):pc+(op==7'h63 ?branch:jump);
 always @(posedge clk) begin

   if(reset) begin
     state<=FETCH;
     pc<=HART==0 ? 64'hffffffff80000000 : 64'hffffffff80000080;
     deadline<=~64'b0;
     ie<=0; pie<=0; prev_m<=0; user_mode<=0; handling<=0;
     sw<=0; msie<=0; mtie<=0; pages<=0; root<=0;
     vector<=0; scratch<=0; epc<=0; cause<=0; tval<=0;
   end
   else case(state)
     SLEEP: if(irq_s || irq_t) state<=FETCH;
     FETCH:
       if((ie || user_mode) && (irq_s || irq_t))
         trap(irq_s?64'h8000000000000003:64'h8000000000000007,pc,0);
       else if(fetch_error) trap(1,pc,pc);
       else if(!fetch_wait) state<=DECODE;
     DECODE: begin
       i<=insn;
       a<=insn[19:15]==0?0:regs[insn[19:15]];
       b<=insn[24:20]==0?0:regs[insn[24:20]];
       state<=EXEC;
     end
     EXEC: begin
       state<=WB;
       pc<=pc+4;
       case(op)
         7'h37: result<=upper;
         7'h17: result<=pc+upper;
         7'h73: begin
           if(i==32'h00100073) trap(3,pc,pc);
           else if(i==32'h00000073) trap(user_mode?8:11,pc,0);
           else if(user_mode) bad;
           else if(i==32'h10500073) state<=SLEEP;
           else if(i==32'h30200073) begin
             pc<=epc; ie<=pie; pie<=1; user_mode<=!prev_m;
             prev_m<=0; handling<=0; state<=FETCH;
           end else if(f[1:0]==0 || !valid || (modify && csr[11:10]==3)) bad;
           else begin
             result<=old;
             if(modify) case(csr)
               12'h300: begin ie<=updated[3];pie<=updated[7];prev_m<=&updated[12:11];end
               12'h304: begin msie<=updated[3];mtie<=updated[7];end
               12'h305: vector<={updated[63:2],2'b0};
               12'h340: scratch<=updated;
               12'h341: epc<={updated[63:2],2'b0};
               12'h342: cause<=updated;
               12'h343: tval<=updated;
               12'h7c0: deadline<=updated;
               12'h7c1: sw<=updated[0];
               12'h7c6: if(HART==0) root<=updated[3:0];
               12'h7c2: pages<=updated[3:0];
               default: ; // mip reflects hardware pending levels
             endcase
           end
         end
         7'h6f,7'h67,7'h63: begin
           if((op==7'h67 && f!=0) || (op==7'h63 && f[2:1]==1)) bad;
           else if(op==7'h63 && !take) state<=FETCH;
           else if(target[1]) trap(0,pc,target);
           else begin
             result<=pc+4;pc<=target;
             if(op==7'h63) state<=FETCH;
           end
         end
         7'h13,7'h33,7'h1b,7'h3b: begin
           result<=word?{{32{alu[31]}},alu[31:0]}:alu;
           if(illegal) bad;
         end
         7'h03,7'h23: begin
           result<=a+(op[5]?simm:imm);
           if((op[5] && f[2]) || f==7) bad; else state<=MEM;
         end
         7'h0f: if(f==0) state<=FETCH; else bad;
         default: bad;
       endcase
     end
     MEM:
       if(!aligned) trap(op[5]?6:4,pc-4,addr);
       else if(bus_error) trap(demand_fault ? (op[5]?15:13) : (op[5]?7:5),pc-4,addr);
       else if(!wait_mem) state<=read?LOAD:FETCH;
     LOAD: begin
       case(f[1:0])
         0: result<={{56{data[7]&~f[2]}},data[7:0]};
         1: result<={{48{data[15]&~f[2]}},data[15:0]};
         2: result<={{32{data[31]&~f[2]}},data[31:0]};
         3: result<=data;
       endcase
       state<=WB;
     end
     WB: begin
       if(rd!=0) regs[rd]<=result;
       state<=FETCH;
     end
     default: state<=STOP;
   endcase
   if(!reset && ipi) sw<=1;
 end
endmodule
