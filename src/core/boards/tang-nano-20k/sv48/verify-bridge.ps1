$dll='C:\Windows\System32\ftd2xx.dll'
$n=385
$src=@"
using System;
using System.Runtime.InteropServices;
public class Bridge$n {
[DllImport(@"$dll")] public static extern uint FT_CreateDeviceInfoList(out uint count);
[DllImport(@"$dll")] public static extern uint FT_GetDeviceInfoDetail(uint index,out uint flags,out uint type,out uint id,out uint loc,byte[] serial,byte[] desc,out IntPtr handle);
public static bool Verify(){
uint count;
if(FT_CreateDeviceInfoList(out count)!=0) return false;
int a=0,b=0;
for(uint i=0;i<count;i++){
uint flags,type,id,loc; IntPtr h;
byte[] s=new byte[32], d=new byte[80];
uint r=FT_GetDeviceInfoDetail(i,out flags,out type,out id,out loc,s,d,out h);
if(r!=0) return false;
if(id==0x4036010 && (flags&1)==0){
 string name=System.Text.Encoding.ASCII.GetString(s).Split((char)0)[0];
 if(loc==385 && name=="A") a++;
 if(loc==386 && name=="B") b++;
}
}
return a==1 && b==1;
}
}
"@
if(-not ('Bridge385' -as [type])){Add-Type -TypeDefinition $src}
if(-not [Bridge385]::Verify()){throw 'Expected free Tang Nano FTDI A/385 and B/386'}
Write-Host 'Verified FTDI A/385 and B/386'
