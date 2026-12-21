/// Resume a system call interrupted by a signal handler. The kernel points
/// a restarted call's number register (`eax`) here; no program issues it
/// itself.
pub const RESTART_SYSCALL: usize = 0;
/// Terminate the calling thread.
pub const EXIT: usize = 1;
/// Read bytes from a file descriptor.
pub const READ: usize = 3;
/// Write bytes to a file descriptor.
pub const WRITE: usize = 4;
/// Close a file descriptor.
pub const CLOSE: usize = 6;
/// Return the calling process's identifier.
pub const GETPID: usize = 20;
/// Duplicate a file descriptor onto the lowest free number.
pub const DUP: usize = 41;
/// Duplicate a file descriptor onto a chosen number.
pub const DUP2: usize = 63;
/// Return the parent process's identifier.
pub const GETPPID: usize = 64;
/// Describe the running kernel: `struct new_utsname`, six 65-byte fields
/// on every architecture.
pub const UNAME: usize = 122;
/// Give up the processor to another runnable task.
pub const SCHED_YIELD: usize = 158;
/// Return the real user identifier. The `32` form: i386's number 24 is
/// the 16-bit one, which is absent for the reason `nr.rs` gives for
/// ARMv7-A's.
pub const GETUID32: usize = 199;
/// Return the real group identifier, the `32` form.
pub const GETGID32: usize = 200;
/// Return the effective user identifier, the `32` form.
pub const GETEUID32: usize = 201;
/// Return the effective group identifier, the `32` form.
pub const GETEGID32: usize = 202;
/// Return the calling thread's identifier.
pub const GETTID: usize = 224;
/// Install a thread-local segment descriptor.
pub const SET_THREAD_AREA: usize = 243;
/// Read a thread-local segment descriptor back.
pub const GET_THREAD_AREA: usize = 244;
/// Terminate every thread in the process.
pub const EXIT_GROUP: usize = 252;
/// Duplicate a file descriptor onto a chosen number, with flags.
pub const DUP3: usize = 330;
/// Create a child process sharing nothing.
pub const FORK: usize = 2;
/// Send a signal to a process or process group.
pub const KILL: usize = 37;
/// Wait for a child, with its resource use: a 32-bit `struct rusage`.
pub const WAIT4: usize = 114;
/// Return from a handler entered without `SA_SIGINFO`, through `sigframe_ia32`.
pub const SIGRETURN: usize = 119;
/// Create a process or thread, `CLONE_BACKWARDS`' order: `tls` before `child_tid`, and `tls` a `struct user_desc`.
pub const CLONE: usize = 120;
/// Return from a handler entered with `SA_SIGINFO`, through `rt_sigframe_ia32`.
pub const RT_SIGRETURN: usize = 173;
/// Examine or change a signal's action: a 32-bit `struct sigaction`.
pub const RT_SIGACTION: usize = 174;
/// Examine or change the blocked mask.
pub const RT_SIGPROCMASK: usize = 175;
/// Wait for a signal with a mask in place.
pub const RT_SIGSUSPEND: usize = 179;
/// Examine or change the alternate signal stack: a 32-bit `stack_t`.
pub const SIGALTSTACK: usize = 186;
/// Create a child sharing memory until it execs or exits.
pub const VFORK: usize = 190;
/// Send a signal to one thread.
pub const TKILL: usize = 238;
/// Send a signal to one thread of a given process.
pub const TGKILL: usize = 270;
/// Open a file by path.
pub const OPEN: usize = 5;
/// Create a file, or truncate it, and open it for writing.
pub const CREAT: usize = 8;
/// Create a hard link.
pub const LINK: usize = 9;
/// Remove a directory entry.
pub const UNLINK: usize = 10;
/// Execute a program, reading `argv` and `envp` as arrays of 32-bit
/// pointers.
pub const EXECVE: usize = 11;
/// Change the working directory by path.
pub const CHDIR: usize = 12;
/// Create a file, device node, pipe or socket name by path.
pub const MKNOD: usize = 14;
/// Change a file's mode by path.
pub const CHMOD: usize = 15;
/// Reposition a file descriptor's offset by a 32-bit signed `off_t`.
pub const LSEEK: usize = 19;
/// Attach a file system.
pub const MOUNT: usize = 21;
/// Check a path's accessibility for the real user.
pub const ACCESS: usize = 33;
/// Flush all file systems.
pub const SYNC: usize = 36;
/// Rename a file.
pub const RENAME: usize = 38;
/// Create a directory.
pub const MKDIR: usize = 39;
/// Remove an empty directory.
pub const RMDIR: usize = 40;
/// Create a pipe, returning two file descriptors.
pub const PIPE: usize = 42;
/// Move the program break, the classic heap boundary.
pub const BRK: usize = 45;
/// Detach a file system.
pub const UMOUNT2: usize = 52;
/// Device-specific control. Only the requests whose argument reads the same
/// at both widths reach a handler; see the kernel's `syscall::compat`.
pub const IOCTL: usize = 54;
/// Manipulate a file descriptor's flags and locks, with the 16-byte 32-bit
/// `flock`.
pub const FCNTL: usize = 55;
/// Set a process's process-group identifier.
pub const SETPGID: usize = 57;
/// Set the file mode creation mask.
pub const UMASK: usize = 60;
/// Change the calling process's root directory.
pub const CHROOT: usize = 61;
/// Return the calling process's process-group identifier.
pub const GETPGRP: usize = 65;
/// Start a new session, with the caller as its leader.
pub const SETSID: usize = 66;
/// Set the host name `uname` reports.
pub const SETHOSTNAME: usize = 74;
/// Create a symbolic link.
pub const SYMLINK: usize = 83;
/// Read a symbolic link's target.
pub const READLINK: usize = 85;
/// Remove a mapping.
pub const MUNMAP: usize = 91;
/// Set a file's length by path, from a 32-bit signed `off_t`.
pub const TRUNCATE: usize = 92;
/// Set an open file's length, from a 32-bit signed `off_t`.
pub const FTRUNCATE: usize = 93;
/// Change an open file's mode.
pub const FCHMOD: usize = 94;
/// Read the nice value of a process, process group or user.
pub const GETPRIORITY: usize = 96;
/// Set the nice value of a process, process group or user.
pub const SETPRIORITY: usize = 97;
/// Flush a file's data and metadata to storage.
pub const FSYNC: usize = 118;
/// Set the NIS domain name `uname` reports.
pub const SETDOMAINNAME: usize = 121;
/// Change the protection of a mapping.
pub const MPROTECT: usize = 125;
/// Return a process's process-group identifier.
pub const GETPGID: usize = 132;
/// Change the working directory to an open directory.
pub const FCHDIR: usize = 133;
/// Reposition a file descriptor's offset, with the offset split across two
/// registers and the result written through a pointer: `_llseek`, for the
/// reason ARMv7-A has it.
pub const LLSEEK: usize = 140;
/// Take or release an advisory lock on a whole open file.
pub const FLOCK: usize = 143;
/// Flush a file-backed mapping to its file.
pub const MSYNC: usize = 144;
/// Scatter-read into a 32-bit `iovec` array.
pub const READV: usize = 145;
/// Gather-write from a 32-bit `iovec` array.
pub const WRITEV: usize = 146;
/// Return a process's session identifier.
pub const GETSID: usize = 147;
/// Flush a file's data, and only the metadata needed to read it back.
pub const FDATASYNC: usize = 148;
/// Set a thread's scheduling parameters.
pub const SCHED_SETPARAM: usize = 154;
/// Read a thread's scheduling parameters.
pub const SCHED_GETPARAM: usize = 155;
/// Set a thread's scheduling policy and parameters.
pub const SCHED_SETSCHEDULER: usize = 156;
/// Read a thread's scheduling policy.
pub const SCHED_GETSCHEDULER: usize = 157;
/// Report the highest priority a scheduling policy allows.
pub const SCHED_GET_PRIORITY_MAX: usize = 159;
/// Report the lowest priority a scheduling policy allows.
pub const SCHED_GET_PRIORITY_MIN: usize = 160;
/// Resize, and possibly move, an existing mapping.
pub const MREMAP: usize = 163;
/// Wait for events on a set of file descriptors.
pub const POLL: usize = 168;
/// Operate on per-process control settings, such as the thread name.
pub const PRCTL: usize = 172;
/// Read at an offset without moving the file position, the offset in two
/// registers, low word first, with no alignment to an even register.
pub const PREAD64: usize = 180;
/// Write at an offset without moving the file position, the offset in two
/// registers as `pread64`'s is.
pub const PWRITE64: usize = 181;
/// Read the current working directory into a buffer.
pub const GETCWD: usize = 183;
/// Read a thread's capability sets.
pub const CAPGET: usize = 184;
/// Set a thread's capability sets.
pub const CAPSET: usize = 185;
/// Map files or anonymous memory, with the file offset counted in 4096-byte
/// units. *Not* interchangeable with [`super::Syscall::Mmap`], i386's
/// number 90, which takes a pointer to its arguments and is not carried.
pub const MMAP2: usize = 192;
/// Set a file's length by path, with the length split across two registers,
/// low word first.
pub const TRUNCATE64: usize = 193;
/// Set an open file's length, with the length split across two registers,
/// low word first.
pub const FTRUNCATE64: usize = 194;
/// Change a file's owner by path without following a final symlink, with
/// 32-bit identifiers. The 16-bit `lchown` at 16 is not carried.
pub const LCHOWN32: usize = 198;
/// Set the real and effective user identifiers.
pub const SETREUID32: usize = 203;
/// Set the real and effective group identifiers.
pub const SETREGID32: usize = 204;
/// Read the supplementary group list.
pub const GETGROUPS32: usize = 205;
/// Replace the supplementary group list.
pub const SETGROUPS32: usize = 206;
/// Change an open file's owner.
pub const FCHOWN32: usize = 207;
/// Set the real, effective and saved user identifiers.
pub const SETRESUID32: usize = 208;
/// Read the real, effective and saved user identifiers.
pub const GETRESUID32: usize = 209;
/// Set the real, effective and saved group identifiers.
pub const SETRESGID32: usize = 210;
/// Read the real, effective and saved group identifiers.
pub const GETRESGID32: usize = 211;
/// Change a file's owner by path.
pub const CHOWN32: usize = 212;
/// Set the user identifier.
pub const SETUID32: usize = 213;
/// Set the group identifier.
pub const SETGID32: usize = 214;
/// Set the user identifier used for file access checks.
pub const SETFSUID32: usize = 215;
/// Set the group identifier used for file access checks.
pub const SETFSGID32: usize = 216;
/// Make another mount the root, and move the old root beneath it.
pub const PIVOT_ROOT: usize = 217;
/// Report which pages of a mapping are resident.
pub const MINCORE: usize = 218;
/// Advise the kernel about future use of a memory range.
pub const MADVISE: usize = 219;
/// Keep a range of pages resident.
pub const MLOCK: usize = 150;
/// Let a range of pages be reclaimed again.
pub const MUNLOCK: usize = 151;
/// Keep every page of the address space resident.
pub const MLOCKALL: usize = 152;
/// Let every page of the address space be reclaimed again.
pub const MUNLOCKALL: usize = 153;
/// Keep a range of pages resident, with flags.
pub const MLOCK2: usize = 376;
/// Read directory entries in the 64-bit layout.
pub const GETDENTS64: usize = 220;
/// Manipulate a file descriptor's flags and locks, with i386's packed
/// 24-byte `flock64`. musl calls it for every `fcntl`, not only the locking
/// commands.
pub const FCNTL64: usize = 221;
/// Start reading a file into the page cache, the offset in two registers,
/// low word first.
pub const READAHEAD: usize = 225;
/// Set an extended attribute by path, following symbolic links.
pub const SETXATTR: usize = 226;
/// Set an extended attribute by path, on a symbolic link itself.
pub const LSETXATTR: usize = 227;
/// Set an extended attribute of an open file.
pub const FSETXATTR: usize = 228;
/// Read an extended attribute by path, following symbolic links.
pub const GETXATTR: usize = 229;
/// Read an extended attribute by path, of a symbolic link itself.
pub const LGETXATTR: usize = 230;
/// Read an extended attribute of an open file.
pub const FGETXATTR: usize = 231;
/// List extended attribute names by path, following symbolic links.
pub const LISTXATTR: usize = 232;
/// List extended attribute names by path, of a symbolic link itself.
pub const LLISTXATTR: usize = 233;
/// List extended attribute names of an open file.
pub const FLISTXATTR: usize = 234;
/// Remove an extended attribute by path, following symbolic links.
pub const REMOVEXATTR: usize = 235;
/// Remove an extended attribute by path, from a symbolic link itself.
pub const LREMOVEXATTR: usize = 236;
/// Remove an extended attribute of an open file.
pub const FREMOVEXATTR: usize = 237;
/// Copy data between two file descriptors, with a 64-bit offset argument.
pub const SENDFILE64: usize = 239;
/// Register the address cleared and woken on thread exit.
pub const SET_TID_ADDRESS: usize = 258;
/// Create an epoll set, the size a hint that is ignored.
pub const EPOLL_CREATE: usize = 254;
/// Add, modify or remove a file descriptor in an epoll set.
pub const EPOLL_CTL: usize = 255;
/// Wait for events on an epoll set.
pub const EPOLL_WAIT: usize = 256;
/// Make an inotify instance, with no flags.
pub const INOTIFY_INIT: usize = 291;
/// Watch a path on an inotify instance.
pub const INOTIFY_ADD_WATCH: usize = 292;
/// Remove a watch from an inotify instance.
pub const INOTIFY_RM_WATCH: usize = 293;
/// Open a file relative to a directory file descriptor.
pub const OPENAT: usize = 295;
/// Create a directory relative to a directory file descriptor.
pub const MKDIRAT: usize = 296;
/// Create a file, device node, pipe or socket name relative to a directory
/// file descriptor.
pub const MKNODAT: usize = 297;
/// Change a file's owner relative to a directory file descriptor.
pub const FCHOWNAT: usize = 298;
/// Remove a directory entry relative to a directory file descriptor.
pub const UNLINKAT: usize = 301;
/// Rename relative to directory file descriptors.
pub const RENAMEAT: usize = 302;
/// Create a hard link relative to directory file descriptors.
pub const LINKAT: usize = 303;
/// Create a symbolic link relative to a directory file descriptor.
pub const SYMLINKAT: usize = 304;
/// Read a symbolic link relative to a directory file descriptor.
pub const READLINKAT: usize = 305;
/// Change a file's mode relative to a directory file descriptor.
pub const FCHMODAT: usize = 306;
/// Check accessibility relative to a directory file descriptor.
pub const FACCESSAT: usize = 307;
/// Detach parts of the calling process's shared execution context.
pub const UNSHARE: usize = 310;
/// Move bytes between a pipe and another descriptor inside the kernel.
pub const SPLICE: usize = 313;
/// Report the processor and NUMA node the caller is running on.
pub const GETCPU: usize = 318;
/// Wait on an epoll set with a signal mask.
pub const EPOLL_PWAIT: usize = 319;
/// Create a signalfd, or change one's mask, with no flags.
pub const SIGNALFD: usize = 321;
/// Create a timer that expires into a descriptor.
pub const TIMERFD_CREATE: usize = 322;
/// Create an eventfd with no flags.
pub const EVENTFD: usize = 323;
/// Allocate or deallocate space in a file, the offset and length each in
/// two registers, low word first.
pub const FALLOCATE: usize = 324;
/// Create a signalfd, or change one's mask, with flags.
pub const SIGNALFD4: usize = 327;
/// Create an eventfd with flags.
pub const EVENTFD2: usize = 328;
/// Create an epoll set with flags.
pub const EPOLL_CREATE1: usize = 329;
/// Create a pipe with flags.
pub const PIPE2: usize = 331;
/// Make an inotify instance, with flags.
pub const INOTIFY_INIT1: usize = 332;
/// Receive several messages in one call, each into an `mmsghdr`, with a
/// 32-bit `timespec` timeout.
pub const RECVMMSG: usize = 337;
/// Read and set a resource limit of any process in one call.
pub const PRLIMIT64: usize = 340;
/// Encode a file handle for a path; opening one back is `open_by_handle_at`.
pub const NAME_TO_HANDLE_AT: usize = 341;
/// Flush the file system holding an open file.
pub const SYNCFS: usize = 344;
/// Send several messages in one call, each described by an `mmsghdr`.
pub const SENDMMSG: usize = 345;
/// Move the calling thread into an existing namespace.
pub const SETNS: usize = 346;
/// Rename with flags, such as `RENAME_NOREPLACE`.
pub const RENAMEAT2: usize = 353;
/// Restrict the system calls a thread may make: `seccomp(2)`.
pub const SECCOMP: usize = 354;
/// Fill a buffer with random bytes.
pub const GETRANDOM: usize = 355;
/// Create an anonymous file living in memory.
pub const MEMFD_CREATE: usize = 356;
/// Execute a program relative to a directory file descriptor, reading
/// `argv` and `envp` as arrays of 32-bit pointers.
pub const EXECVEAT: usize = 358;
/// Issue a process-wide memory barrier.
pub const MEMBARRIER: usize = 375;
/// Copy a range of one regular file into another inside the kernel.
pub const COPY_FILE_RANGE: usize = 377;
/// Stat a file with an explicit field mask and 64-bit timestamps.
pub const STATX: usize = 383;
/// Read a clock into a 64-bit `timespec`. musl has been time64 since 1.2,
/// so this, not [`super::Syscall::ClockGettime`], is what a current 32-bit
/// binary calls.
pub const CLOCK_GETTIME64: usize = 403;
/// Set a clock from a 64-bit `timespec`.
pub const CLOCK_SETTIME64: usize = 404;
/// Read a clock's resolution into a 64-bit `timespec`.
pub const CLOCK_GETRES_TIME64: usize = 406;
/// Sleep against a chosen clock, with 64-bit `timespec` arguments.
pub const CLOCK_NANOSLEEP_TIME64: usize = 407;
/// Read a timerfd's time left and interval into 64-bit `timespec`s.
pub const TIMERFD_GETTIME64: usize = 410;
/// Arm or disarm a timerfd from 64-bit `timespec`s.
pub const TIMERFD_SETTIME64: usize = 411;
/// Set a file's times from two 64-bit `timespec`s.
pub const UTIMENSAT_TIME64: usize = 412;
/// Poll with a signal mask and a 64-bit `timespec`. The 32-bit `ppoll` at
/// 309 is not carried: its timeout is two `long`s.
pub const PPOLL_TIME64: usize = 414;
/// Wait on, or wake, a futex, with a 64-bit `timespec` timeout. and the one
/// a time64 musl's locks actually reach.
pub const FUTEX_TIME64: usize = 422;
/// Every System V IPC operation, as a call number (`SEMOP`, `SEMGET`,
/// `SEMCTL`, `SEMTIMEDOP`, the message and shared-memory ones) with the
/// `IPC_64` version in its upper half, and five arguments: what glibc on
/// i386 calls for the semaphores, and musl too, having no direct numbers.
pub const IPC: usize = 117;
/// Create or look up a System V semaphore set: the direct number Linux
/// 5.1 gave i386.
pub const SEMGET: usize = 393;
/// Query or control a System V semaphore set, directly. The `cmd` carries
/// `IPC_64` as it does through [`IPC`].
pub const SEMCTL: usize = 394;
/// [`RECVMMSG`] with a 64-bit `timespec` timeout: what a time64 libc calls.
pub const RECVMMSG_TIME64: usize = 417;
/// Operate on System V semaphores with a 64-bit `timespec` timeout. i386
/// has no direct `semop` or 32-bit `semtimedop`; those go through [`IPC`].
pub const SEMTIMEDOP_TIME64: usize = 420;
/// Create or look up a System V shared memory segment, directly: the
/// number Linux 5.1 gave i386.
pub const SHMGET: usize = 395;
/// Query or control a System V shared memory segment, directly. The
/// `cmd` carries `IPC_64` as it does through [`IPC`].
pub const SHMCTL: usize = 396;
/// Attach a System V shared memory segment, directly; the address is the
/// answer, where [`IPC`]'s `SHMAT` stores it through a pointer.
pub const SHMAT: usize = 397;
/// Detach a System V shared memory segment, directly.
pub const SHMDT: usize = 398;
/// Report the blocked signals that are pending.
pub const RT_SIGPENDING: usize = 176;
/// Sleep until a signal arrives.
pub const PAUSE: usize = 29;
/// Make a pidfd: a descriptor for a process, readable once it has ended.
pub const PIDFD_OPEN: usize = 434;
/// Open a file from a versioned argument structure.
pub const OPENAT2: usize = 437;
/// Check accessibility with flags, the form musl now prefers.
pub const FACCESSAT2: usize = 439;
/// Wait on an epoll set with a signal mask and a nanosecond timeout.
pub const EPOLL_PWAIT2: usize = 441;
/// Wait on up to 128 futex words at once, until one is woken: what
/// Proton's Wine waits through for its fsync.
pub const FUTEX_WAITV: usize = 449;
/// Report a filesystem's usage by path into the packed 84-byte
/// `struct statfs64`, which is ARMv7-A's too.
pub const STATFS64: usize = 268;
/// Report the usage of an open file's filesystem, as [`STATFS64`].
pub const FSTATFS64: usize = 269;
/// Report uptime, load and memory into the 64-byte 32-bit `struct
/// sysinfo`.
pub const SYSINFO: usize = 116;
/// Restart, halt or power off the machine.
pub const REBOOT: usize = 88;
/// Read or clear the kernel log.
pub const SYSLOG: usize = 103;
/// Set a thread's processor mask.
pub const SCHED_SETAFFINITY: usize = 241;
/// Read a thread's processor mask, in a buffer a whole number of 32-bit
/// words long.
pub const SCHED_GETAFFINITY: usize = 242;
/// Set a thread's scheduling policy and attributes, its slice request among
/// them (`struct sched_attr`).
pub const SCHED_SETATTR: usize = 351;
/// Read a thread's scheduling policy and attributes.
pub const SCHED_GETATTR: usize = 352;
/// Wait for descriptors with a signal mask and a 64-bit `timespec`, the
/// sets and the mask pair in 32-bit words. The 32-bit `pselect6` at 308
/// and `_newselect` at 142 are not carried: their timeouts are `long`s.
pub const PSELECT6_TIME64: usize = 413;
/// Report process times into four 32-bit `clock_t`s.
pub const TIMES: usize = 43;
/// Report resource use into the 72-byte 32-bit `struct rusage`.
pub const GETRUSAGE: usize = 77;
/// Sleep for a relative time in two 32-bit fields. musl calls it for any
/// request whose seconds fit, before `clock_nanosleep_time64`.
pub const NANOSLEEP: usize = 162;
/// Sleep against a chosen clock, with 32-bit `timespec`s.
pub const CLOCK_NANOSLEEP: usize = 267;
/// Wait on, or wake, a futex, with a 32-bit `timespec` timeout: what musl's
/// timed waits call whenever the seconds fit.
pub const FUTEX: usize = 240;
/// Read a clock into a 32-bit `timespec`.
pub const CLOCK_GETTIME: usize = 265;
/// Read a clock's resolution into a 32-bit `timespec`.
pub const CLOCK_GETRES: usize = 266;
/// Set a clock from a 32-bit `timespec`.
pub const CLOCK_SETTIME: usize = 264;
/// Poll with a signal mask and a 32-bit `timespec`.
pub const PPOLL: usize = 309;
/// Wait for descriptor sets with a signal mask and a 32-bit `timespec`.
pub const PSELECT6: usize = 308;
/// Wait for descriptor sets with a 32-bit `timeval`: `select`, whose older
/// number 82 takes a block of arguments in memory and is not carried.
pub const NEWSELECT: usize = 142;
/// Set a file's times from two 32-bit `timespec`s.
pub const UTIMENSAT: usize = 320;
/// Arm or disarm a timerfd from 32-bit `timespec`s.
pub const TIMERFD_SETTIME: usize = 325;
/// Read a timerfd's time left and interval into 32-bit `timespec`s.
pub const TIMERFD_GETTIME: usize = 326;
/// Read the wall clock into a 32-bit `timeval`.
pub const GETTIMEOFDAY: usize = 78;
/// Set the wall clock from a 32-bit `timeval`.
pub const SETTIMEOFDAY: usize = 79;
/// Read the wall clock in whole seconds, as a 32-bit `time_t`.
pub const TIME: usize = 13;
/// Read or adjust the clock discipline through the 128-byte
/// `old_timex32`.
pub const ADJTIMEX: usize = 124;
/// [`ADJTIMEX`] for a named clock.
pub const CLOCK_ADJTIME: usize = 343;
/// [`ADJTIMEX`] for a named clock, through the 208-byte `__kernel_timex`.
pub const CLOCK_ADJTIME64: usize = 405;
/// Deliver `SIGALRM` after a number of seconds. i386 kept it where ARM's
/// EABI dropped it, and musl calls it.
pub const ALARM: usize = 27;
/// Every socket operation, as a sub-call and a block of 32-bit arguments:
/// what glibc on i386 calls.
pub const SOCKETCALL: usize = 102;
/// Read a resource limit into a 32-bit `struct rlimit`: glibc's
/// `getrlimit`, whose `RLIM_INFINITY` is `~0` in 32 bits. The older
/// `getrlimit` at 76, which clamps to `0x7fffffff`, is not carried.
pub const UGETRLIMIT: usize = 191;
/// Set a resource limit from a 32-bit `struct rlimit`.
pub const SETRLIMIT: usize = 75;
/// Register the robust futex list: a 12-byte 32-bit `robust_list_head`,
/// which glibc registers in every process and thread.
pub const SET_ROBUST_LIST: usize = 311;
/// Read the robust futex list's head and size back, as 32-bit words.
pub const GET_ROBUST_LIST: usize = 312;
/// Stat a file by path into i386's 96-byte `struct stat64`: what old
/// glibc's `__xstat64` calls, which Valve's binaries link against.
pub const STAT64: usize = 195;
/// As [`STAT64`], not following a final symbolic link.
pub const LSTAT64: usize = 196;
/// As [`STAT64`], for an open file.
pub const FSTAT64: usize = 197;
/// As [`STAT64`], relative to a directory descriptor.
pub const FSTATAT64: usize = 300;
/// Register restartable sequences; refused, as it is for every program.
pub const RSEQ: usize = 386;
/// Wait for a child's change of state, into a 32-bit `siginfo` and
/// `rusage`.
pub const WAITID: usize = 284;
/// Create a socket.
pub const SOCKET: usize = 359;
/// Create a connected pair of sockets.
pub const SOCKETPAIR: usize = 360;
/// Bind a socket to an address.
pub const BIND: usize = 361;
/// Connect a socket to an address.
pub const CONNECT: usize = 362;
/// Mark a socket as accepting connections.
pub const LISTEN: usize = 363;
/// Accept a connection, with flags for the new descriptor.
pub const ACCEPT4: usize = 364;
/// Read a socket option; a `timeval` option is two 32-bit fields.
pub const GETSOCKOPT: usize = 365;
/// Set a socket option; a `timeval` option is two 32-bit fields.
pub const SETSOCKOPT: usize = 366;
/// Read a socket's own address.
pub const GETSOCKNAME: usize = 367;
/// Read the address a socket is connected to.
pub const GETPEERNAME: usize = 368;
/// Send a message, to an address if one is given.
pub const SENDTO: usize = 369;
/// Send a message described by a 32-bit `msghdr`.
pub const SENDMSG: usize = 370;
/// Receive a message and the address it came from.
pub const RECVFROM: usize = 371;
/// Receive a message described by a 32-bit `msghdr`.
pub const RECVMSG: usize = 372;
/// Shut down one or both directions of a connection.
pub const SHUTDOWN: usize = 373;
