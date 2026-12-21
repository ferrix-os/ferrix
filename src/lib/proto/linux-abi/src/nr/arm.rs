/// Resume a system call interrupted by a signal handler. The kernel points
/// a restarted call's number register (`r7`) here; no program issues it
/// itself. `__NR_SYSCALL_BASE` is zero on the EABI, so this is bare zero.
pub const RESTART_SYSCALL: usize = 0;
/// Terminate the calling thread.
pub const EXIT: usize = 1;
/// Create a child process sharing nothing.
pub const FORK: usize = 2;
/// Read bytes from a file descriptor.
pub const READ: usize = 3;
/// Write bytes to a file descriptor.
pub const WRITE: usize = 4;
/// Open a file by path.
pub const OPEN: usize = 5;
/// Close a file descriptor.
pub const CLOSE: usize = 6;
/// Create a file, or truncate it, and open it for writing.
pub const CREAT: usize = 8;
/// Create a hard link.
pub const LINK: usize = 9;
/// Remove a directory entry.
pub const UNLINK: usize = 10;
/// Replace the current process image with a program.
pub const EXECVE: usize = 11;
/// Change the working directory by path.
pub const CHDIR: usize = 12;
/// Create a file, device node, pipe or socket name by path.
pub const MKNOD: usize = 14;
/// Change a file's mode by path.
pub const CHMOD: usize = 15;
/// Reposition a file descriptor's offset.
pub const LSEEK: usize = 19;
/// Return the calling process's identifier.
pub const GETPID: usize = 20;
/// Attach a file system.
pub const MOUNT: usize = 21;
/// Sleep until a signal arrives.
pub const PAUSE: usize = 29;
/// Check a path's accessibility for the real user.
pub const ACCESS: usize = 33;
/// Flush all file systems.
pub const SYNC: usize = 36;
/// Send a signal to a process or process group.
pub const KILL: usize = 37;
/// Rename a file.
pub const RENAME: usize = 38;
/// Create a directory.
pub const MKDIR: usize = 39;
/// Remove an empty directory.
pub const RMDIR: usize = 40;
/// Duplicate a file descriptor onto the lowest free number.
pub const DUP: usize = 41;
/// Create a pipe, returning two file descriptors.
pub const PIPE: usize = 42;
/// Report the CPU time used by the process and its children.
pub const TIMES: usize = 43;
/// Move the program break, the classic heap boundary.
pub const BRK: usize = 45;
/// Turn process accounting on or off.
pub const ACCT: usize = 51;
/// Detach a file system.
pub const UMOUNT2: usize = 52;
/// Device-specific control operation on a file descriptor.
pub const IOCTL: usize = 54;
/// Manipulate a file descriptor's flags and locks.
pub const FCNTL: usize = 55;
/// Set a process's process-group identifier.
pub const SETPGID: usize = 57;
/// Set the file mode creation mask.
pub const UMASK: usize = 60;
/// Duplicate a file descriptor onto a chosen number.
pub const DUP2: usize = 63;
/// Return the parent process's identifier.
pub const GETPPID: usize = 64;
/// Return the calling process's process-group identifier.
pub const GETPGRP: usize = 65;
/// Start a new session, with the caller as its leader.
pub const SETSID: usize = 66;
/// Set the host name `uname` reports.
pub const SETHOSTNAME: usize = 74;
/// Set a resource limit; superseded by `prlimit64`.
pub const SETRLIMIT: usize = 75;
/// Report accumulated resource usage.
pub const GETRUSAGE: usize = 77;
/// Read the wall clock, the obsolete predecessor of `clock_gettime`.
pub const GETTIMEOFDAY: usize = 78;
/// Set the wall clock, the obsolete predecessor of `clock_settime`.
pub const SETTIMEOFDAY: usize = 79;
/// Create a symbolic link.
pub const SYMLINK: usize = 83;
/// Read a symbolic link's target.
pub const READLINK: usize = 85;
/// Start swapping to a file or device.
pub const SWAPON: usize = 87;
/// Reboot, halt or power off the machine.
pub const REBOOT: usize = 88;
/// Remove a mapping.
pub const MUNMAP: usize = 91;
/// Set a file's length by path.
pub const TRUNCATE: usize = 92;
/// Set an open file's length.
pub const FTRUNCATE: usize = 93;
/// Change an open file's mode.
pub const FCHMOD: usize = 94;
/// Read the nice value of a process, process group or user.
pub const GETPRIORITY: usize = 96;
/// Set the nice value of a process, process group or user.
pub const SETPRIORITY: usize = 97;
/// Read or control the kernel log buffer.
pub const SYSLOG: usize = 103;
/// Arm or disarm an interval timer.
pub const SETITIMER: usize = 104;
/// Read an interval timer.
pub const GETITIMER: usize = 105;
/// Simulate a hangup on the calling process's terminal.
pub const VHANGUP: usize = 111;
/// Wait for a child to change state, reporting resource usage.
pub const WAIT4: usize = 114;
/// Stop swapping to a file or device.
pub const SWAPOFF: usize = 115;
/// Report system-wide memory and load statistics.
pub const SYSINFO: usize = 116;
/// Flush a file's data and metadata to storage.
pub const FSYNC: usize = 118;
/// Return from a handler entered without `SA_SIGINFO`, through the frame
/// that has no `siginfo` in front of it.
pub const SIGRETURN: usize = 119;
/// Create a process or thread; the primitive behind `fork` and `pthread`.
pub const CLONE: usize = 120;
/// Set the NIS domain name `uname` reports.
pub const SETDOMAINNAME: usize = 121;
/// Report kernel name and version.
pub const UNAME: usize = 122;
/// Read or tune the system clock's discipline.
pub const ADJTIMEX: usize = 124;
/// Change the protection of a mapping.
pub const MPROTECT: usize = 125;
/// Load a kernel module from a buffer.
pub const INIT_MODULE: usize = 128;
/// Unload a kernel module.
pub const DELETE_MODULE: usize = 129;
/// Return a process's process-group identifier.
pub const GETPGID: usize = 132;
/// Change the working directory to an open directory.
pub const FCHDIR: usize = 133;
/// Read or set the process's execution domain.
pub const PERSONALITY: usize = 136;
/// Reposition a file descriptor's offset, with the offset split across
/// two registers and the result written through a pointer. ARMv7-A only,
/// because a 32-bit register cannot carry a 64-bit offset and the return
/// register cannot carry one back.
pub const LLSEEK: usize = 140;
/// Wait for readiness on sets of file descriptors, with a `timeval` timeout.
pub const NEWSELECT: usize = 142;
/// Take or release an advisory lock on a whole open file.
pub const FLOCK: usize = 143;
/// Flush a file-backed mapping to its file.
pub const MSYNC: usize = 144;
/// Read into several buffers in one call.
pub const READV: usize = 145;
/// Write from several buffers in one call.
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
/// Yield the processor to another runnable thread.
pub const SCHED_YIELD: usize = 158;
/// Report the highest priority a scheduling policy allows.
pub const SCHED_GET_PRIORITY_MAX: usize = 159;
/// Report the lowest priority a scheduling policy allows.
pub const SCHED_GET_PRIORITY_MIN: usize = 160;
/// Report a thread's round-robin time slice.
pub const SCHED_RR_GET_INTERVAL: usize = 161;
/// Sleep for a duration, resumable after a signal.
pub const NANOSLEEP: usize = 162;
/// Resize, and possibly move, an existing mapping.
pub const MREMAP: usize = 163;
/// Wait for events on a set of file descriptors.
pub const POLL: usize = 168;
/// Operate on per-process control settings, such as the thread name.
pub const PRCTL: usize = 172;
/// Return from a signal handler, restoring the interrupted context.
pub const RT_SIGRETURN: usize = 173;
/// Install a signal handler.
pub const RT_SIGACTION: usize = 174;
/// Change the blocked signal mask.
pub const RT_SIGPROCMASK: usize = 175;
/// Report the blocked signals that are pending.
pub const RT_SIGPENDING: usize = 176;
/// Wait for one of a set of signals, with a timeout.
pub const RT_SIGTIMEDWAIT: usize = 177;
/// Send a signal with caller-supplied `siginfo` to a process.
pub const RT_SIGQUEUEINFO: usize = 178;
/// Replace the signal mask and wait for a signal.
pub const RT_SIGSUSPEND: usize = 179;
/// Read at an explicit offset, leaving the file position alone.
pub const PREAD64: usize = 180;
/// Write at an explicit offset, leaving the file position alone.
pub const PWRITE64: usize = 181;
/// Read the current working directory into a buffer.
pub const GETCWD: usize = 183;
/// Read a thread's capability sets.
pub const CAPGET: usize = 184;
/// Set a thread's capability sets.
pub const CAPSET: usize = 185;
/// Install or query the alternate signal stack.
pub const SIGALTSTACK: usize = 186;
/// Create a child sharing the address space, suspending the parent.
pub const VFORK: usize = 190;
/// Read a resource limit; superseded by `prlimit64`.
pub const UGETRLIMIT: usize = 191;
/// Map files or anonymous memory, with the file offset counted in
/// 4096-byte units. ARMv7-A only, and *not* interchangeable with
/// [`super::Syscall::Mmap`]: the sixth argument must be multiplied by 4096
/// before use, and a handler that forgets maps the wrong part of the
/// file.
pub const MMAP2: usize = 192;
/// Set a file's length by path, with the length split across two
/// registers. ARMv7-A only.
pub const TRUNCATE64: usize = 193;
/// Set an open file's length, with the length split across two registers.
/// ARMv7-A only.
pub const FTRUNCATE64: usize = 194;
/// Stat a file by path, following symlinks, into `struct stat64`. ARMv7-A
/// only: the 32-bit `stat` it replaced cannot express a file larger than
/// 2 GiB.
pub const STAT64: usize = 195;
/// Stat a file by path without following a final symlink, into `struct
/// stat64`. ARMv7-A only.
pub const LSTAT64: usize = 196;
/// Stat an open file descriptor into `struct stat64`. ARMv7-A only.
pub const FSTAT64: usize = 197;
/// Change a file's owner by path without following a final symlink, with
/// 32-bit identifiers. The 16-bit `lchown` at 16 is not carried.
pub const LCHOWN32: usize = 198;
/// Return the real user identifier.
pub const GETUID32: usize = 199;
/// Return the real group identifier.
pub const GETGID32: usize = 200;
/// Return the effective user identifier.
pub const GETEUID32: usize = 201;
/// Return the effective group identifier.
pub const GETEGID32: usize = 202;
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
/// Read directory entries in the 64-bit layout.
pub const GETDENTS64: usize = 217;
/// Report which pages of a mapping are resident.
pub const MINCORE: usize = 219;
/// Advise the kernel about future use of a memory range.
pub const MADVISE: usize = 220;
/// Keep a range of pages resident.
pub const MLOCK: usize = 150;
/// Let a range of pages be reclaimed again.
pub const MUNLOCK: usize = 151;
/// Keep every page of the address space resident.
pub const MLOCKALL: usize = 152;
/// Let every page of the address space be reclaimed again.
pub const MUNLOCKALL: usize = 153;
/// Keep a range of pages resident, with flags.
pub const MLOCK2: usize = 390;
/// Manipulate a file descriptor's flags and locks, with 64-bit `flock64`
/// structures. ARMv7-A only; musl calls it for every `fcntl`, not only
/// the locking commands.
pub const FCNTL64: usize = 221;
/// Return the calling thread's identifier.
pub const GETTID: usize = 224;
/// Ask for a range of a file to be read into the page cache ahead of use.
pub const READAHEAD: usize = 225;
/// Send a signal to a thread by thread identifier.
pub const TKILL: usize = 238;
/// Copy data between two file descriptors, with a 64-bit offset argument.
/// ARMv7-A's form of [`super::Syscall::Sendfile`].
pub const SENDFILE64: usize = 239;
/// Wait on, or wake, a futex; the primitive under every musl lock.
pub const FUTEX: usize = 240;
/// Set a thread's processor affinity mask.
pub const SCHED_SETAFFINITY: usize = 241;
/// Read a thread's processor affinity mask.
pub const SCHED_GETAFFINITY: usize = 242;
/// Set a thread's scheduling policy and attributes, its slice request among
/// them (`struct sched_attr`).
pub const SCHED_SETATTR: usize = 380;
/// Read a thread's scheduling policy and attributes.
pub const SCHED_GETATTR: usize = 381;
/// Terminate every thread in the process.
pub const EXIT_GROUP: usize = 248;
/// Create an epoll set, the size a hint that is ignored.
pub const EPOLL_CREATE: usize = 250;
/// Add, modify or remove a file descriptor in an epoll set.
pub const EPOLL_CTL: usize = 251;
/// Wait for events on an epoll set.
pub const EPOLL_WAIT: usize = 252;
/// Register the address cleared and woken on thread exit.
pub const SET_TID_ADDRESS: usize = 256;
/// Set a clock.
pub const CLOCK_SETTIME: usize = 262;
/// Read a clock.
pub const CLOCK_GETTIME: usize = 263;
/// Read a clock's resolution into a 32-bit `timespec`.
pub const CLOCK_GETRES: usize = 264;
/// Sleep against a chosen clock, optionally until an absolute time.
pub const CLOCK_NANOSLEEP: usize = 265;
/// Report file system statistics by path, into `struct statfs64`. ARMv7-A
/// only, and it takes the structure's size as an explicit second
/// argument, which [`super::Syscall::Statfs`] does not.
pub const STATFS64: usize = 266;
/// Report file system statistics for an open file, into `struct
/// statfs64`. ARMv7-A only, with the same explicit size argument as
/// [`super::Syscall::Statfs64`].
pub const FSTATFS64: usize = 267;
/// Send a signal to a thread, checked against its thread group.
pub const TGKILL: usize = 268;
/// Wait for a child to change state, without necessarily reaping it.
pub const WAITID: usize = 280;
/// Create a socket.
pub const SOCKET: usize = 281;
/// Bind a socket to a local address.
pub const BIND: usize = 282;
/// Connect a socket to an address.
pub const CONNECT: usize = 283;
/// Mark a socket as accepting connections.
pub const LISTEN: usize = 284;
/// Accept a connection on a listening socket.
pub const ACCEPT: usize = 285;
/// Read a socket's local address.
pub const GETSOCKNAME: usize = 286;
/// Read the address of a socket's peer.
pub const GETPEERNAME: usize = 287;
/// Create a pair of connected sockets.
pub const SOCKETPAIR: usize = 288;
/// Send a message on a connected socket: EABI's own call, which the
/// generic table folded into `sendto`. glibc's armhf `send` makes it.
pub const SEND: usize = 289;
/// Send a message on a socket, optionally to an address.
pub const SENDTO: usize = 290;
/// Receive a message from a connected socket: EABI's own call beside
/// `recvfrom`, and the one glibc's armhf `recv` makes.
pub const RECV: usize = 291;
/// Receive a message from a socket, with its source address.
pub const RECVFROM: usize = 292;
/// Shut down part or all of a full-duplex connection.
pub const SHUTDOWN: usize = 293;
/// Set a socket option.
pub const SETSOCKOPT: usize = 294;
/// Read a socket option.
pub const GETSOCKOPT: usize = 295;
/// Send a message with ancillary data on a socket.
pub const SENDMSG: usize = 296;
/// Receive a message with ancillary data from a socket.
pub const RECVMSG: usize = 297;
/// Operate on the semaphores in a System V set.
pub const SEMOP: usize = 298;
/// Create or look up a System V semaphore set.
pub const SEMGET: usize = 299;
/// Query or control a System V semaphore set.
pub const SEMCTL: usize = 300;
/// Send a message to a System V message queue.
pub const MSGSND: usize = 301;
/// Receive a message from a System V message queue.
pub const MSGRCV: usize = 302;
/// Create or look up a System V message queue.
pub const MSGGET: usize = 303;
/// Query or control a System V message queue.
pub const MSGCTL: usize = 304;
/// Attach a System V shared memory segment.
pub const SHMAT: usize = 305;
/// Detach a System V shared memory segment.
pub const SHMDT: usize = 306;
/// Create or look up a System V shared memory segment.
pub const SHMGET: usize = 307;
/// Query or control a System V shared memory segment.
pub const SHMCTL: usize = 308;
/// Operate on System V semaphores, giving up after a timeout.
pub const SEMTIMEDOP: usize = 312;
/// Set a process's I/O scheduling class and priority.
pub const IOPRIO_SET: usize = 314;
/// Read a process's I/O scheduling class and priority.
pub const IOPRIO_GET: usize = 315;
/// Make an inotify instance, with no flags.
pub const INOTIFY_INIT: usize = 316;
/// Watch a path on an inotify instance.
pub const INOTIFY_ADD_WATCH: usize = 317;
/// Remove a watch from an inotify instance.
pub const INOTIFY_RM_WATCH: usize = 318;
/// Open a file relative to a directory file descriptor.
pub const OPENAT: usize = 322;
/// Create a directory relative to a directory file descriptor.
pub const MKDIRAT: usize = 323;
/// Create a file, device node, pipe or socket name relative to a
/// directory file descriptor.
pub const MKNODAT: usize = 324;
/// Change a file's owner relative to a directory file descriptor.
pub const FCHOWNAT: usize = 325;
/// Stat a file relative to a directory file descriptor, into `struct
/// stat64`. ARMv7-A's form of [`super::Syscall::Newfstatat`], which it cannot
/// share because the structure written back has a different layout.
pub const FSTATAT64: usize = 327;
/// Remove a directory entry relative to a directory file descriptor.
pub const UNLINKAT: usize = 328;
/// Rename relative to directory file descriptors.
pub const RENAMEAT: usize = 329;
/// Create a hard link relative to directory file descriptors.
pub const LINKAT: usize = 330;
/// Create a symbolic link relative to a directory file descriptor.
pub const SYMLINKAT: usize = 331;
/// Read a symbolic link relative to a directory file descriptor.
pub const READLINKAT: usize = 332;
/// Change a file's mode relative to a directory file descriptor.
pub const FCHMODAT: usize = 333;
/// Check accessibility relative to a directory file descriptor.
pub const FACCESSAT: usize = 334;
/// Wait for readiness on descriptor sets, with a signal mask and a `timespec`.
pub const PSELECT6: usize = 335;
/// Poll with a signal mask and a `timespec` timeout.
pub const PPOLL: usize = 336;
/// Detach parts of the calling process's shared execution context.
pub const UNSHARE: usize = 337;
/// Register the robust futex list, walked when a thread dies holding a
/// lock.
pub const SET_ROBUST_LIST: usize = 338;
/// Read a thread's robust futex list.
pub const GET_ROBUST_LIST: usize = 339;
/// Move bytes between a pipe and another descriptor inside the kernel.
pub const SPLICE: usize = 340;
/// Report the processor and NUMA node the caller is running on.
pub const GETCPU: usize = 345;
/// Wait on an epoll set with a signal mask.
pub const EPOLL_PWAIT: usize = 346;
/// Set a file's times from two `timespec`s of two `long`s -- 32 bits each
/// here. [`UTIMENSAT_TIME64`] is the form a time64 musl calls.
pub const UTIMENSAT: usize = 348;
/// Create a signalfd, or change one's mask, with no flags.
pub const SIGNALFD: usize = 349;
/// Create a timer that expires into a descriptor.
pub const TIMERFD_CREATE: usize = 350;
/// Create an eventfd with no flags.
pub const EVENTFD: usize = 351;
/// Arm or disarm a timerfd, from `itimerspec`s of two 32-bit `timespec`s.
/// [`TIMERFD_SETTIME64`] is the form a time64 musl calls.
pub const TIMERFD_SETTIME: usize = 353;
/// Read a timerfd's time left and interval into 32-bit `timespec`s.
/// [`TIMERFD_GETTIME64`] is the form a time64 musl calls.
pub const TIMERFD_GETTIME: usize = 354;
/// Create a signalfd, or change one's mask, with flags.
pub const SIGNALFD4: usize = 355;
/// Create an eventfd with flags.
pub const EVENTFD2: usize = 356;
/// Create an epoll set with flags.
pub const EPOLL_CREATE1: usize = 357;
/// Duplicate a file descriptor onto a chosen number with flags.
pub const DUP3: usize = 358;
/// Create a pipe with flags.
pub const PIPE2: usize = 359;
/// Make an inotify instance, with flags.
pub const INOTIFY_INIT1: usize = 360;
/// Receive several messages in one call, each into an `mmsghdr`, with a
/// 32-bit `timespec` timeout.
pub const RECVMMSG: usize = 365;
/// Accept a connection, with flags for the new descriptor.
pub const ACCEPT4: usize = 366;
/// Read and set a resource limit of any process in one call.
pub const PRLIMIT64: usize = 369;
/// Encode a file handle for a path; opening one back is `open_by_handle_at`.
pub const NAME_TO_HANDLE_AT: usize = 370;
/// Read or tune a chosen clock's discipline.
pub const CLOCK_ADJTIME: usize = 372;
/// Send several messages in one call, each described by an `mmsghdr`.
pub const SENDMMSG: usize = 374;
/// Move the calling thread into an existing namespace.
pub const SETNS: usize = 375;
/// Load a kernel module from a file descriptor.
pub const FINIT_MODULE: usize = 379;
/// Rename with flags, such as `RENAME_NOREPLACE`.
pub const RENAMEAT2: usize = 382;
/// Restrict the system calls a thread may make: `seccomp(2)`.
pub const SECCOMP: usize = 383;
/// Fill a buffer with random bytes.
pub const GETRANDOM: usize = 384;
/// Create an anonymous file living in memory.
pub const MEMFD_CREATE: usize = 385;
/// Execute a program named by a file descriptor.
pub const EXECVEAT: usize = 387;
/// Issue a process-wide memory barrier.
pub const MEMBARRIER: usize = 389;
/// Copy a range of one regular file into another inside the kernel.
pub const COPY_FILE_RANGE: usize = 391;
/// Stat a file with an explicit field mask and 64-bit timestamps.
pub const STATX: usize = 397;
/// Register a restartable sequence area.
pub const RSEQ: usize = 398;
/// Read a clock into a 64-bit `timespec`. ARMv7-A only. musl has been
/// time64 since 1.2, so this, not [`super::Syscall::ClockGettime`], is what a
/// current 32-bit binary calls.
pub const CLOCK_GETTIME64: usize = 403;
/// Set a clock from a 64-bit `timespec`. ARMv7-A only.
pub const CLOCK_SETTIME64: usize = 404;
/// Read or tune a chosen clock's discipline, with 64-bit time fields.
/// ARMv7-A only.
pub const CLOCK_ADJTIME64: usize = 405;
/// Read a clock's resolution into a 64-bit `timespec`. ARMv7-A only.
pub const CLOCK_GETRES_TIME64: usize = 406;
/// Sleep against a chosen clock, with 64-bit `timespec` arguments.
/// ARMv7-A only.
pub const CLOCK_NANOSLEEP_TIME64: usize = 407;
/// Read a timerfd's time left and interval into 64-bit `timespec`s.
/// ARMv7-A only.
pub const TIMERFD_GETTIME64: usize = 410;
/// Arm or disarm a timerfd from 64-bit `timespec`s. ARMv7-A only.
pub const TIMERFD_SETTIME64: usize = 411;
/// Set a file's times from two 64-bit `timespec`s. ARMv7-A only.
pub const UTIMENSAT_TIME64: usize = 412;
/// Wait for readiness on descriptor sets, with a signal mask and a 64-bit
/// `timespec`. ARMv7-A only.
pub const PSELECT6_TIME64: usize = 413;
/// Poll with a signal mask and a 64-bit `timespec`. The timeout is a pair
/// of 64-bit fields rather than the 32-bit pair [`PPOLL`] takes.
pub const PPOLL_TIME64: usize = 414;
/// [`RECVMMSG`] with a 64-bit `timespec` timeout: what a time64 libc calls.
pub const RECVMMSG_TIME64: usize = 417;
/// Operate on System V semaphores, with a 64-bit `timespec` timeout.
pub const SEMTIMEDOP_TIME64: usize = 420;
/// Wait for one of a set of signals, with a 64-bit `timespec` timeout.
/// ARMv7-A only.
pub const RT_SIGTIMEDWAIT_TIME64: usize = 421;
/// Wait on, or wake, a futex, with a 64-bit `timespec` timeout. ARMv7-A
/// only, and the one a time64 musl's locks actually reach.
pub const FUTEX_TIME64: usize = 422;
/// Report a thread's round-robin time slice into a 64-bit `timespec`.
/// ARMv7-A only.
pub const SCHED_RR_GET_INTERVAL_TIME64: usize = 423;
/// Send a signal to the process a pidfd refers to.
pub const PIDFD_SEND_SIGNAL: usize = 424;
/// Make a pidfd: a descriptor for a process, readable once it has ended.
pub const PIDFD_OPEN: usize = 434;
/// Create a process or thread from a versioned argument structure.
pub const CLONE3: usize = 435;
/// Open a file from a versioned argument structure.
pub const OPENAT2: usize = 437;
/// Check accessibility with flags, the form musl now prefers.
pub const FACCESSAT2: usize = 439;
/// Wait on an epoll set with a signal mask and a nanosecond timeout.
pub const EPOLL_PWAIT2: usize = 441;

/// The base of the ARM-private call range, `__ARM_NR_BASE`.
/// Four registers and two cache operations that no other architecture
/// needs, parked far above the shared table so that a number added to it
/// can never collide with one of these.
pub const ARM_PRIVATE_BASE: usize = 0x000f_0000;

/// Make a range coherent between the data and instruction caches.
pub const ARM_CACHEFLUSH: usize = ARM_PRIVATE_BASE + 2;
/// Set the thread pointer read through `TPIDRURO`.
pub const ARM_SET_TLS: usize = ARM_PRIVATE_BASE + 5;

// -- Filesystem control and extended attributes, from `unistd-common.h` --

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
/// Make another mount the root, and move the old root beneath it.
pub const PIVOT_ROOT: usize = 218;
/// Reserve or release storage for a range of an open file.
pub const FALLOCATE: usize = 352;
/// Change the calling process's root directory.
pub const CHROOT: usize = 61;
/// Flush the file system holding an open file.
pub const SYNCFS: usize = 373;
