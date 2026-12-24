"""Check only a fresh boot, including the actual script output in order."""
from pathlib import Path
import sys
build=Path(__file__).parent/'build'
log=Path(sys.argv[1]).read_text(encoding="ascii")
start='Ferrix RV64 JTAG stage 1: handoff verified'
assert start in log
lines=log[log.rindex(start):].splitlines()
checks=[
    'U-mode ELF: 1 demand fault, fd 1 wrote 23 bytes, exit_group(42), 3 frames returned',
    'clone execve wait4: both slots preempted, exit 37 twice',
    'initrd mounted, /tmp /dev /proc ready',
    'BusyBox sh -c',
    *(build/'expected.txt').read_text().splitlines(),
    'BusyBox exit 7, all seven lines matched',
    'command 0: ls -R /proc',
    '/proc:', 'cpuinfo','meminfo','self','','/proc/self:','exe','maps',
    'exit 0','command 1: cat /proc/self/maps',
    *(build/'maps').read_text().splitlines(),
    'exit 0','command 2: sh -c tmpfs',
    *(build/'tmp-expected.txt').read_text().splitlines(),
    'exit 8, six execs and waits passed',
    'Ferrix RV64 stage 8: FERRIX-BOOT-OK stages 1-8'
]
assert lines[1:3]==['KernelEntry BootInfo v10, initrd at 0xfa0000','initrd SHA256 verified']
i=lines.index(checks[0])
assert lines[i:i+len(checks)]==checks,lines[i:i+len(checks)]
assert not any('boot failed' in s or 'panic' in s for s in lines)
print('Verified stage 8 handoff, process tests, procfs, maps, tmpfs and statuses')
