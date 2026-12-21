//! System call numbers, and the translation from a number to a call.
//!
//! There is no single Linux system call table. Ferrix's three architectures
//! use three of them: x86-64 kept the numbering it grew
//! (`arch/x86/entry/syscalls/syscall_64.tbl`), every architecture added after
//! 2011 -- AArch64 included -- uses the generic table in
//! `include/uapi/asm-generic/unistd.h`, and ARMv7-A carries the EABI table in
//! `arch/arm/include/uapi/asm/unistd-common.h`, which predates both. The same
//! call has a different number on each, some calls exist on only one, and a
//! binary compiled for one architecture never sees the others' numbers.
//!
//! A fourth arrives on x86-64 itself: a 32-bit program running there calls
//! through `int $0x80` with i386's numbers (`arch/x86/entry/syscalls/
//! syscall_32.tbl`), and [`from_i386`] reads those (`docs/I386.md`).
//!
//! The kernel should not care. [`from_x86_64`], [`from_aarch64`],
//! [`from_arm`] and [`from_i386`] map each table's raw number onto one [`Syscall`], and
//! the dispatcher matches on that. An unknown number maps to [`None`], which
//! the caller answers with [`crate::errno::Errno::ENOSYS`] — the same thing
//! Linux does.
//!
//! # The 32-bit architecture is not just a third column
//!
//! ARMv7-A does not merely renumber the same calls. A 32-bit register cannot
//! carry a file offset, a file size or a post-2038 `time_t`, so the calls that
//! pass one exist twice, and the wider form is a *different call with a
//! different signature*: [`Syscall::Mmap2`] counts its offset in pages rather
//! than bytes, [`Syscall::Llseek`] returns its result through a pointer, and
//! [`Syscall::Fstat64`] writes a structure `fstat` would not recognise. Those
//! are separate [`Syscall`] variants for exactly that reason -- folding them
//! onto their 64-bit namesakes would hand a handler arguments it would
//! silently misread.
//!
//! # What is here
//!
//! Enough of the table for a static-musl program to start and run: process and
//! thread creation, memory, files, signals, futexes, time and the handful of
//! socket calls musl uses. Calls whose numbers were not verified against the
//! kernel source are absent rather than guessed, because a wrong number is a
//! call silently dispatched to the wrong handler, while a missing one is an
//! `ENOSYS` that names itself.
//!
//! The pre-2.4 16-bit credential calls (`getuid`, `setuid`, `setresuid` and
//! their kin, scattered between ARMv7-A numbers 23 and 171) are deliberately
//! absent for the same reason: musl
//! issues only the `32` forms, so a call arriving on one of the old numbers is
//! more likely a mistake than a request, and `ENOSYS` says so.

/// System call numbers for x86-64.
///
/// From `arch/x86/entry/syscalls/syscall_64.tbl`, the 64-bit ABI rather than
/// the x32 one.
pub mod x86_64 {
    /// Read bytes from a file descriptor.
    pub const READ: usize = 0;
    /// Write bytes to a file descriptor.
    pub const WRITE: usize = 1;
    /// Open a file by path. AArch64 has no equivalent; musl uses `openat`
    /// there. ARMv7-A kept it, at a number of its own.
    pub const OPEN: usize = 2;
    /// Close a file descriptor.
    pub const CLOSE: usize = 3;
    /// Stat a file by path, following symlinks.
    pub const STAT: usize = 4;
    /// Stat an open file descriptor.
    pub const FSTAT: usize = 5;
    /// Stat a file by path without following a final symlink.
    pub const LSTAT: usize = 6;
    /// Wait for events on a set of file descriptors.
    pub const POLL: usize = 7;
    /// Reposition a file descriptor's offset.
    pub const LSEEK: usize = 8;
    /// Map files or anonymous memory into the address space.
    pub const MMAP: usize = 9;
    /// Change the protection of a mapping.
    pub const MPROTECT: usize = 10;
    /// Remove a mapping.
    pub const MUNMAP: usize = 11;
    /// Move the program break, the classic heap boundary.
    pub const BRK: usize = 12;
    /// Install a signal handler.
    pub const RT_SIGACTION: usize = 13;
    /// Change the blocked signal mask.
    pub const RT_SIGPROCMASK: usize = 14;
    /// Return from a signal handler, restoring the interrupted context.
    pub const RT_SIGRETURN: usize = 15;
    /// Resume a system call interrupted by a signal handler. The kernel points
    /// a restarted call's number register here; no program issues it itself.
    pub const RESTART_SYSCALL: usize = 219;
    /// Device-specific control operation on a file descriptor.
    pub const IOCTL: usize = 16;
    /// Read at an explicit offset, leaving the file position alone.
    pub const PREAD64: usize = 17;
    /// Write at an explicit offset, leaving the file position alone.
    pub const PWRITE64: usize = 18;
    /// Read into several buffers in one call.
    pub const READV: usize = 19;
    /// Write from several buffers in one call.
    pub const WRITEV: usize = 20;
    /// Check a path's accessibility for the real user.
    pub const ACCESS: usize = 21;
    /// Create a pipe, returning two file descriptors.
    pub const PIPE: usize = 22;
    /// Wait for readiness on sets of file descriptors, with a `timeval` timeout.
    pub const SELECT: usize = 23;
    /// Yield the processor to another runnable thread.
    pub const SCHED_YIELD: usize = 24;
    /// Resize, and possibly move, an existing mapping.
    pub const MREMAP: usize = 25;
    /// Flush a file-backed mapping to its file.
    pub const MSYNC: usize = 26;
    /// Report which pages of a mapping are resident.
    pub const MINCORE: usize = 27;
    /// Advise the kernel about future use of a memory range.
    pub const MADVISE: usize = 28;
    /// Keep a range of pages resident.
    pub const MLOCK: usize = 149;
    /// Let a range of pages be reclaimed again.
    pub const MUNLOCK: usize = 150;
    /// Keep every page of the address space resident.
    pub const MLOCKALL: usize = 151;
    /// Let every page of the address space be reclaimed again.
    pub const MUNLOCKALL: usize = 152;
    /// Keep a range of pages resident, with flags.
    pub const MLOCK2: usize = 325;
    /// Create or look up a System V shared memory segment.
    pub const SHMGET: usize = 29;
    /// Attach a System V shared memory segment.
    pub const SHMAT: usize = 30;
    /// Query or control a System V shared memory segment.
    pub const SHMCTL: usize = 31;
    /// Duplicate a file descriptor onto the lowest free number.
    pub const DUP: usize = 32;
    /// Duplicate a file descriptor onto a chosen number.
    pub const DUP2: usize = 33;
    /// Sleep until a signal arrives.
    pub const PAUSE: usize = 34;
    /// Sleep for a duration, resumable after a signal.
    pub const NANOSLEEP: usize = 35;
    /// Read an interval timer.
    pub const GETITIMER: usize = 36;
    /// Arrange for `SIGALRM` after a number of seconds.
    pub const ALARM: usize = 37;
    /// Arm or disarm an interval timer.
    pub const SETITIMER: usize = 38;
    /// Return the calling process's identifier.
    pub const GETPID: usize = 39;
    /// Copy data between two file descriptors inside the kernel.
    pub const SENDFILE: usize = 40;
    /// Create a socket.
    pub const SOCKET: usize = 41;
    /// Connect a socket to an address.
    pub const CONNECT: usize = 42;
    /// Accept a connection on a listening socket.
    pub const ACCEPT: usize = 43;
    /// Send a message on a socket, optionally to an address.
    pub const SENDTO: usize = 44;
    /// Receive a message from a socket, with its source address.
    pub const RECVFROM: usize = 45;
    /// Send a message with ancillary data on a socket.
    pub const SENDMSG: usize = 46;
    /// Receive a message with ancillary data from a socket.
    pub const RECVMSG: usize = 47;
    /// Shut down part or all of a full-duplex connection.
    pub const SHUTDOWN: usize = 48;
    /// Bind a socket to a local address.
    pub const BIND: usize = 49;
    /// Mark a socket as accepting connections.
    pub const LISTEN: usize = 50;
    /// Read a socket's local address.
    pub const GETSOCKNAME: usize = 51;
    /// Read the address of a socket's peer.
    pub const GETPEERNAME: usize = 52;
    /// Create a pair of connected sockets.
    pub const SOCKETPAIR: usize = 53;
    /// Set a socket option.
    pub const SETSOCKOPT: usize = 54;
    /// Read a socket option.
    pub const GETSOCKOPT: usize = 55;
    /// Create a process or thread; the primitive behind `fork` and `pthread`.
    pub const CLONE: usize = 56;
    /// Create a child process sharing nothing.
    pub const FORK: usize = 57;
    /// Create a child sharing the address space, suspending the parent.
    pub const VFORK: usize = 58;
    /// Replace the current process image with a program.
    pub const EXECVE: usize = 59;
    /// Terminate the calling thread.
    pub const EXIT: usize = 60;
    /// Wait for a child to change state, reporting resource usage.
    pub const WAIT4: usize = 61;
    /// Send a signal to a process or process group.
    pub const KILL: usize = 62;
    /// Report kernel name and version.
    pub const UNAME: usize = 63;
    /// Create or look up a System V semaphore set.
    pub const SEMGET: usize = 64;
    /// Operate on the semaphores in a System V set.
    pub const SEMOP: usize = 65;
    /// Query or control a System V semaphore set.
    pub const SEMCTL: usize = 66;
    /// Detach a System V shared memory segment.
    pub const SHMDT: usize = 67;
    /// Create or look up a System V message queue.
    pub const MSGGET: usize = 68;
    /// Send a message to a System V message queue.
    pub const MSGSND: usize = 69;
    /// Receive a message from a System V message queue.
    pub const MSGRCV: usize = 70;
    /// Query or control a System V message queue.
    pub const MSGCTL: usize = 71;
    /// Manipulate a file descriptor's flags and locks.
    pub const FCNTL: usize = 72;
    /// Take or release an advisory lock on a whole open file.
    pub const FLOCK: usize = 73;
    /// Flush a file's data and metadata to storage.
    pub const FSYNC: usize = 74;
    /// Flush a file's data, and only the metadata needed to read it back.
    pub const FDATASYNC: usize = 75;
    /// Set a file's length by path.
    pub const TRUNCATE: usize = 76;
    /// Set an open file's length.
    pub const FTRUNCATE: usize = 77;
    /// Read the current working directory into a buffer.
    pub const GETCWD: usize = 79;
    /// Change the working directory by path.
    pub const CHDIR: usize = 80;
    /// Change the working directory to an open directory.
    pub const FCHDIR: usize = 81;
    /// Rename a file.
    pub const RENAME: usize = 82;
    /// Create a directory.
    pub const MKDIR: usize = 83;
    /// Remove an empty directory.
    pub const RMDIR: usize = 84;
    /// Create a file, or truncate it, and open it for writing: `open` with
    /// `O_CREAT | O_WRONLY | O_TRUNC`. x86-64 and ARMv7-A only.
    pub const CREAT: usize = 85;
    /// Create a hard link.
    pub const LINK: usize = 86;
    /// Remove a directory entry.
    pub const UNLINK: usize = 87;
    /// Create a symbolic link.
    pub const SYMLINK: usize = 88;
    /// Read a symbolic link's target.
    pub const READLINK: usize = 89;
    /// Change a file's mode by path.
    pub const CHMOD: usize = 90;
    /// Change an open file's mode.
    pub const FCHMOD: usize = 91;
    /// Change a file's owner by path.
    pub const CHOWN: usize = 92;
    /// Change an open file's owner.
    pub const FCHOWN: usize = 93;
    /// Change a file's owner by path, without following a final symlink.
    pub const LCHOWN: usize = 94;
    /// Set the file mode creation mask.
    pub const UMASK: usize = 95;
    /// Read the wall clock, the obsolete predecessor of `clock_gettime`.
    pub const GETTIMEOFDAY: usize = 96;
    /// Read a resource limit; superseded by `prlimit64`.
    pub const GETRLIMIT: usize = 97;
    /// Report accumulated resource usage.
    pub const GETRUSAGE: usize = 98;
    /// Report system-wide memory and load statistics.
    pub const SYSINFO: usize = 99;
    /// Report the CPU time used by the process and its children.
    pub const TIMES: usize = 100;
    /// Return the real user identifier.
    pub const GETUID: usize = 102;
    /// Read or control the kernel log buffer.
    pub const SYSLOG: usize = 103;
    /// Return the real group identifier.
    pub const GETGID: usize = 104;
    /// Set the user identifier.
    pub const SETUID: usize = 105;
    /// Set the group identifier.
    pub const SETGID: usize = 106;
    /// Return the effective user identifier.
    pub const GETEUID: usize = 107;
    /// Return the effective group identifier.
    pub const GETEGID: usize = 108;
    /// Set a process's process-group identifier.
    pub const SETPGID: usize = 109;
    /// Return the parent process's identifier.
    pub const GETPPID: usize = 110;
    /// Return the calling process's process-group identifier.
    pub const GETPGRP: usize = 111;
    /// Start a new session, with the caller as its leader.
    pub const SETSID: usize = 112;
    /// Set the real and effective user identifiers.
    pub const SETREUID: usize = 113;
    /// Set the real and effective group identifiers.
    pub const SETREGID: usize = 114;
    /// Read the supplementary group list.
    pub const GETGROUPS: usize = 115;
    /// Replace the supplementary group list.
    pub const SETGROUPS: usize = 116;
    /// Set the real, effective and saved user identifiers.
    pub const SETRESUID: usize = 117;
    /// Read the real, effective and saved user identifiers.
    pub const GETRESUID: usize = 118;
    /// Set the real, effective and saved group identifiers.
    pub const SETRESGID: usize = 119;
    /// Read the real, effective and saved group identifiers.
    pub const GETRESGID: usize = 120;
    /// Return a process's process-group identifier.
    pub const GETPGID: usize = 121;
    /// Set the user identifier used for file access checks.
    pub const SETFSUID: usize = 122;
    /// Set the group identifier used for file access checks.
    pub const SETFSGID: usize = 123;
    /// Return a process's session identifier.
    pub const GETSID: usize = 124;
    /// Read a thread's capability sets.
    pub const CAPGET: usize = 125;
    /// Set a thread's capability sets.
    pub const CAPSET: usize = 126;
    /// Report the blocked signals that are pending.
    pub const RT_SIGPENDING: usize = 127;
    /// Wait for one of a set of signals, with a timeout.
    pub const RT_SIGTIMEDWAIT: usize = 128;
    /// Send a signal with caller-supplied `siginfo` to a process.
    pub const RT_SIGQUEUEINFO: usize = 129;
    /// Replace the signal mask and wait for a signal.
    pub const RT_SIGSUSPEND: usize = 130;
    /// Install or query the alternate signal stack.
    pub const SIGALTSTACK: usize = 131;
    /// Create a file, device node, pipe or socket name by path.
    pub const MKNOD: usize = 133;
    /// Read or set the process's execution domain.
    pub const PERSONALITY: usize = 135;
    /// Report file system statistics by path.
    pub const STATFS: usize = 137;
    /// Report file system statistics for an open file.
    pub const FSTATFS: usize = 138;
    /// Read the nice value of a process, process group or user.
    pub const GETPRIORITY: usize = 140;
    /// Set the nice value of a process, process group or user.
    pub const SETPRIORITY: usize = 141;
    /// Set a thread's scheduling parameters.
    pub const SCHED_SETPARAM: usize = 142;
    /// Read a thread's scheduling parameters.
    pub const SCHED_GETPARAM: usize = 143;
    /// Set a thread's scheduling policy and parameters.
    pub const SCHED_SETSCHEDULER: usize = 144;
    /// Read a thread's scheduling policy.
    pub const SCHED_GETSCHEDULER: usize = 145;
    /// Report the highest priority a scheduling policy allows.
    pub const SCHED_GET_PRIORITY_MAX: usize = 146;
    /// Report the lowest priority a scheduling policy allows.
    pub const SCHED_GET_PRIORITY_MIN: usize = 147;
    /// Report a thread's round-robin time slice.
    pub const SCHED_RR_GET_INTERVAL: usize = 148;
    /// Simulate a hangup on the calling process's terminal.
    pub const VHANGUP: usize = 153;
    /// Operate on per-process control settings, such as the thread name.
    pub const PRCTL: usize = 157;
    /// Read or set an architecture register, notably `FS_BASE` for TLS.
    ///
    /// x86-64 only. AArch64 writes its thread pointer to `TPIDR_EL0` directly,
    /// so the generic table never needed the call; ARMv7-A cannot write its
    /// own either, and asks through [`super::arm::ARM_SET_TLS`] instead.
    pub const ARCH_PRCTL: usize = 158;
    /// Read or tune the system clock's discipline.
    pub const ADJTIMEX: usize = 159;
    /// Set a resource limit; superseded by `prlimit64`.
    pub const SETRLIMIT: usize = 160;
    /// Flush all file systems.
    pub const SYNC: usize = 162;
    /// Turn process accounting on or off.
    pub const ACCT: usize = 163;
    /// Set the wall clock, the obsolete predecessor of `clock_settime`.
    pub const SETTIMEOFDAY: usize = 164;
    /// Attach a file system.
    pub const MOUNT: usize = 165;
    /// Detach a file system.
    pub const UMOUNT2: usize = 166;
    /// Start swapping to a file or device.
    pub const SWAPON: usize = 167;
    /// Stop swapping to a file or device.
    pub const SWAPOFF: usize = 168;
    /// Reboot, halt or power off the machine.
    pub const REBOOT: usize = 169;
    /// Set the host name `uname` reports.
    pub const SETHOSTNAME: usize = 170;
    /// Set the NIS domain name `uname` reports.
    pub const SETDOMAINNAME: usize = 171;
    /// Load a kernel module from a buffer.
    pub const INIT_MODULE: usize = 175;
    /// Unload a kernel module.
    pub const DELETE_MODULE: usize = 176;
    /// Return the calling thread's identifier.
    pub const GETTID: usize = 186;
    /// Ask for a range of a file to be read into the page cache ahead of use.
    pub const READAHEAD: usize = 187;
    /// Send a signal to a thread by thread identifier.
    pub const TKILL: usize = 200;
    /// Read the wall clock in whole seconds, older still than `gettimeofday`.
    pub const TIME: usize = 201;
    /// Wait on, or wake, a futex; the primitive under every musl lock.
    pub const FUTEX: usize = 202;
    /// Set a thread's processor affinity mask.
    pub const SCHED_SETAFFINITY: usize = 203;
    /// Read a thread's processor affinity mask.
    pub const SCHED_GETAFFINITY: usize = 204;
    /// Set a thread's scheduling policy and attributes, its slice request among
    /// them (`struct sched_attr`).
    pub const SCHED_SETATTR: usize = 314;
    /// Read a thread's scheduling policy and attributes.
    pub const SCHED_GETATTR: usize = 315;
    /// Read directory entries in the 64-bit layout.
    pub const GETDENTS64: usize = 217;
    /// Register the address cleared and woken on thread exit.
    pub const SET_TID_ADDRESS: usize = 218;
    /// Operate on System V semaphores, giving up after a timeout.
    pub const SEMTIMEDOP: usize = 220;
    /// Set a clock.
    pub const CLOCK_SETTIME: usize = 227;
    /// Read a clock.
    pub const CLOCK_GETTIME: usize = 228;
    /// Read a clock's resolution.
    pub const CLOCK_GETRES: usize = 229;
    /// Sleep against a chosen clock, optionally until an absolute time.
    pub const CLOCK_NANOSLEEP: usize = 230;
    /// Terminate every thread in the process.
    pub const EXIT_GROUP: usize = 231;
    /// Create an epoll set, the size a hint that is ignored.
    pub const EPOLL_CREATE: usize = 213;
    /// Wait for events on an epoll set.
    pub const EPOLL_WAIT: usize = 232;
    /// Add, modify or remove a file descriptor in an epoll set.
    pub const EPOLL_CTL: usize = 233;
    /// Send a signal to a thread, checked against its thread group.
    pub const TGKILL: usize = 234;
    /// Wait for a child to change state, without necessarily reaping it.
    pub const WAITID: usize = 247;
    /// Set a process's I/O scheduling class and priority.
    pub const IOPRIO_SET: usize = 251;
    /// Read a process's I/O scheduling class and priority.
    pub const IOPRIO_GET: usize = 252;
    /// Make an inotify instance, with no flags. x86-64 and ARMv7-A only.
    pub const INOTIFY_INIT: usize = 253;
    /// Watch a path on an inotify instance.
    pub const INOTIFY_ADD_WATCH: usize = 254;
    /// Remove a watch from an inotify instance.
    pub const INOTIFY_RM_WATCH: usize = 255;
    /// Open a file relative to a directory file descriptor.
    pub const OPENAT: usize = 257;
    /// Create a directory relative to a directory file descriptor.
    pub const MKDIRAT: usize = 258;
    /// Create a file, device node, pipe or socket name relative to a
    /// directory file descriptor.
    pub const MKNODAT: usize = 259;
    /// Change a file's owner relative to a directory file descriptor.
    pub const FCHOWNAT: usize = 260;
    /// Stat a file relative to a directory file descriptor.
    pub const NEWFSTATAT: usize = 262;
    /// Remove a directory entry relative to a directory file descriptor.
    pub const UNLINKAT: usize = 263;
    /// Rename relative to directory file descriptors.
    pub const RENAMEAT: usize = 264;
    /// Create a hard link relative to directory file descriptors.
    pub const LINKAT: usize = 265;
    /// Create a symbolic link relative to a directory file descriptor.
    pub const SYMLINKAT: usize = 266;
    /// Read a symbolic link relative to a directory file descriptor.
    pub const READLINKAT: usize = 267;
    /// Change a file's mode relative to a directory file descriptor.
    pub const FCHMODAT: usize = 268;
    /// Check accessibility relative to a directory file descriptor.
    pub const FACCESSAT: usize = 269;
    /// Wait for readiness on descriptor sets, with a signal mask and a `timespec`.
    pub const PSELECT6: usize = 270;
    /// Poll with a signal mask and a `timespec` timeout.
    pub const PPOLL: usize = 271;
    /// Detach parts of the calling process's shared execution context.
    pub const UNSHARE: usize = 272;
    /// Register the robust futex list, walked when a thread dies holding a lock.
    pub const SET_ROBUST_LIST: usize = 273;
    /// Read a thread's robust futex list.
    pub const GET_ROBUST_LIST: usize = 274;
    /// Move bytes between a pipe and another descriptor inside the kernel.
    pub const SPLICE: usize = 275;
    /// Set a file's access and modification times, to the nanosecond.
    pub const UTIMENSAT: usize = 280;
    /// Wait on an epoll set with a signal mask.
    pub const EPOLL_PWAIT: usize = 281;
    /// Create a signalfd, or change one's mask, with no flags.
    pub const SIGNALFD: usize = 282;
    /// Create a timer that expires into a descriptor.
    pub const TIMERFD_CREATE: usize = 283;
    /// Create an eventfd with no flags.
    pub const EVENTFD: usize = 284;
    /// Arm or disarm a timerfd.
    pub const TIMERFD_SETTIME: usize = 286;
    /// Read a timerfd's time left and interval.
    pub const TIMERFD_GETTIME: usize = 287;
    /// Accept a connection, with flags for the new descriptor.
    pub const ACCEPT4: usize = 288;
    /// Create a signalfd, or change one's mask, with flags.
    pub const SIGNALFD4: usize = 289;
    /// Create an eventfd with flags.
    pub const EVENTFD2: usize = 290;
    /// Create an epoll set with flags.
    pub const EPOLL_CREATE1: usize = 291;
    /// Duplicate a file descriptor onto a chosen number with flags.
    pub const DUP3: usize = 292;
    /// Create a pipe with flags.
    pub const PIPE2: usize = 293;
    /// Make an inotify instance, with flags.
    pub const INOTIFY_INIT1: usize = 294;
    /// Receive several messages in one call, each into an `mmsghdr`.
    pub const RECVMMSG: usize = 299;
    /// Read and set a resource limit of any process in one call.
    pub const PRLIMIT64: usize = 302;
    /// Encode a file handle for a path; opening one back is `open_by_handle_at`.
    pub const NAME_TO_HANDLE_AT: usize = 303;
    /// Read or tune a chosen clock's discipline.
    pub const CLOCK_ADJTIME: usize = 305;
    /// Send several messages in one call, each described by an `mmsghdr`.
    pub const SENDMMSG: usize = 307;
    /// Move the calling thread into an existing namespace.
    pub const SETNS: usize = 308;
    /// Report the processor and NUMA node the caller is running on.
    pub const GETCPU: usize = 309;
    /// Load a kernel module from a file descriptor.
    pub const FINIT_MODULE: usize = 313;
    /// Rename with flags, such as `RENAME_NOREPLACE`.
    pub const RENAMEAT2: usize = 316;
    /// Restrict the system calls a thread may make: `seccomp(2)`.
    pub const SECCOMP: usize = 317;
    /// Fill a buffer with random bytes.
    pub const GETRANDOM: usize = 318;
    /// Create an anonymous file living in memory.
    pub const MEMFD_CREATE: usize = 319;
    /// Execute a program named by a file descriptor.
    pub const EXECVEAT: usize = 322;
    /// Issue a process-wide memory barrier.
    pub const MEMBARRIER: usize = 324;
    /// Copy a range of one regular file into another inside the kernel.
    pub const COPY_FILE_RANGE: usize = 326;
    /// Stat a file with an explicit field mask and 64-bit timestamps.
    pub const STATX: usize = 332;
    /// Register a restartable sequence area.
    pub const RSEQ: usize = 334;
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
    /// Wait on up to 128 futex words at once, until one is woken: what
    /// Proton's Wine waits through for its fsync.
    pub const FUTEX_WAITV: usize = 449;

    // -- Filesystem control and extended attributes, from `syscall_64.tbl` --

    /// Set an extended attribute by path, following symbolic links.
    pub const SETXATTR: usize = 188;
    /// Set an extended attribute by path, on a symbolic link itself.
    pub const LSETXATTR: usize = 189;
    /// Set an extended attribute of an open file.
    pub const FSETXATTR: usize = 190;
    /// Read an extended attribute by path, following symbolic links.
    pub const GETXATTR: usize = 191;
    /// Read an extended attribute by path, of a symbolic link itself.
    pub const LGETXATTR: usize = 192;
    /// Read an extended attribute of an open file.
    pub const FGETXATTR: usize = 193;
    /// List extended attribute names by path, following symbolic links.
    pub const LISTXATTR: usize = 194;
    /// List extended attribute names by path, of a symbolic link itself.
    pub const LLISTXATTR: usize = 195;
    /// List extended attribute names of an open file.
    pub const FLISTXATTR: usize = 196;
    /// Remove an extended attribute by path, following symbolic links.
    pub const REMOVEXATTR: usize = 197;
    /// Remove an extended attribute by path, from a symbolic link itself.
    pub const LREMOVEXATTR: usize = 198;
    /// Remove an extended attribute of an open file.
    pub const FREMOVEXATTR: usize = 199;
    /// Make another mount the root, and move the old root beneath it.
    pub const PIVOT_ROOT: usize = 155;
    /// Reserve or release storage for a range of an open file.
    pub const FALLOCATE: usize = 285;
    /// Change the calling process's root directory.
    pub const CHROOT: usize = 161;
    /// Flush the file system holding an open file.
    pub const SYNCFS: usize = 306;
}

/// System call numbers for AArch64.
///
/// From `include/uapi/asm-generic/unistd.h`, which AArch64 uses unmodified.
/// The table deliberately omits the path-based calls that have an `*at`
/// equivalent, so there is no `open`, `stat`, `lstat`, `poll`, `pipe`, `dup2`,
/// `fork`, `vfork`, `access`, `rename`, `mkdir`, `rmdir`, `unlink`, `symlink`,
/// `readlink`, `chmod` or `chown` here — musl calls the `*at` forms. There is
/// no `arch_prctl` either, since the thread pointer is a writable register, and
/// no `alarm`, `pause`, `select` or `getpgrp`: musl reaches those through
/// `setitimer`, `ppoll`, `pselect6` and `getpgid(0)`.
pub mod aarch64 {
    /// Read the current working directory into a buffer.
    pub const GETCWD: usize = 17;
    /// Create an eventfd with flags.
    pub const EVENTFD2: usize = 19;
    /// Create an epoll set with flags.
    pub const EPOLL_CREATE1: usize = 20;
    /// Add, modify or remove a file descriptor in an epoll set.
    pub const EPOLL_CTL: usize = 21;
    /// Wait on an epoll set with a signal mask.
    ///
    /// The generic table has no plain `epoll_wait`: musl passes a null mask.
    pub const EPOLL_PWAIT: usize = 22;
    /// Duplicate a file descriptor onto the lowest free number.
    pub const DUP: usize = 23;
    /// Duplicate a file descriptor onto a chosen number with flags.
    pub const DUP3: usize = 24;
    /// Manipulate a file descriptor's flags and locks.
    pub const FCNTL: usize = 25;
    /// Make an inotify instance, with flags.
    pub const INOTIFY_INIT1: usize = 26;
    /// Watch a path on an inotify instance.
    pub const INOTIFY_ADD_WATCH: usize = 27;
    /// Remove a watch from an inotify instance.
    pub const INOTIFY_RM_WATCH: usize = 28;
    /// Device-specific control operation on a file descriptor.
    pub const IOCTL: usize = 29;
    /// Set a process's I/O scheduling class and priority.
    pub const IOPRIO_SET: usize = 30;
    /// Read a process's I/O scheduling class and priority.
    pub const IOPRIO_GET: usize = 31;
    /// Take or release an advisory lock on a whole open file.
    pub const FLOCK: usize = 32;
    /// Create a file, device node, pipe or socket name relative to a
    /// directory file descriptor.
    pub const MKNODAT: usize = 33;
    /// Create a directory relative to a directory file descriptor.
    pub const MKDIRAT: usize = 34;
    /// Remove a directory entry relative to a directory file descriptor.
    pub const UNLINKAT: usize = 35;
    /// Create a symbolic link relative to a directory file descriptor.
    pub const SYMLINKAT: usize = 36;
    /// Create a hard link relative to directory file descriptors.
    pub const LINKAT: usize = 37;
    /// Rename relative to directory file descriptors.
    pub const RENAMEAT: usize = 38;
    /// Rename a file, with flags such as `RENAME_NOREPLACE`.
    pub const RENAMEAT2: usize = 276;
    /// Detach a file system.
    pub const UMOUNT2: usize = 39;
    /// Attach a file system.
    pub const MOUNT: usize = 40;
    /// Report file system statistics by path.
    pub const STATFS: usize = 43;
    /// Report file system statistics for an open file.
    pub const FSTATFS: usize = 44;
    /// Set a file's length by path.
    pub const TRUNCATE: usize = 45;
    /// Set an open file's length.
    pub const FTRUNCATE: usize = 46;
    /// Check accessibility relative to a directory file descriptor.
    pub const FACCESSAT: usize = 48;
    /// Change the working directory by path.
    pub const CHDIR: usize = 49;
    /// Change the working directory to an open directory.
    pub const FCHDIR: usize = 50;
    /// Change an open file's mode.
    pub const FCHMOD: usize = 52;
    /// Change a file's mode relative to a directory file descriptor.
    pub const FCHMODAT: usize = 53;
    /// Change a file's owner relative to a directory file descriptor.
    pub const FCHOWNAT: usize = 54;
    /// Change an open file's owner.
    pub const FCHOWN: usize = 55;
    /// Open a file relative to a directory file descriptor.
    pub const OPENAT: usize = 56;
    /// Close a file descriptor.
    pub const CLOSE: usize = 57;
    /// Simulate a hangup on the calling process's terminal.
    pub const VHANGUP: usize = 58;
    /// Create a pipe with flags.
    pub const PIPE2: usize = 59;
    /// Read directory entries in the 64-bit layout.
    pub const GETDENTS64: usize = 61;
    /// Reposition a file descriptor's offset.
    pub const LSEEK: usize = 62;
    /// Read bytes from a file descriptor.
    pub const READ: usize = 63;
    /// Write bytes to a file descriptor.
    pub const WRITE: usize = 64;
    /// Read into several buffers in one call.
    pub const READV: usize = 65;
    /// Write from several buffers in one call.
    pub const WRITEV: usize = 66;
    /// Read at an explicit offset, leaving the file position alone.
    pub const PREAD64: usize = 67;
    /// Write at an explicit offset, leaving the file position alone.
    pub const PWRITE64: usize = 68;
    /// Copy data between two file descriptors inside the kernel.
    pub const SENDFILE: usize = 71;
    /// Wait for readiness on descriptor sets, with a signal mask and a `timespec`.
    pub const PSELECT6: usize = 72;
    /// Poll with a signal mask and a `timespec` timeout.
    pub const PPOLL: usize = 73;
    /// Create a signalfd, or change one's mask, with flags.
    pub const SIGNALFD4: usize = 74;
    /// Move bytes between a pipe and another descriptor inside the kernel.
    pub const SPLICE: usize = 76;
    /// Read a symbolic link relative to a directory file descriptor.
    pub const READLINKAT: usize = 78;
    /// Stat a file relative to a directory file descriptor.
    pub const NEWFSTATAT: usize = 79;
    /// Stat an open file descriptor.
    pub const FSTAT: usize = 80;
    /// Flush all file systems.
    pub const SYNC: usize = 81;
    /// Flush a file's data and metadata to storage.
    pub const FSYNC: usize = 82;
    /// Flush a file's data, and only the metadata needed to read it back.
    pub const FDATASYNC: usize = 83;
    /// Create a timer that expires into a descriptor.
    pub const TIMERFD_CREATE: usize = 85;
    /// Arm or disarm a timerfd.
    pub const TIMERFD_SETTIME: usize = 86;
    /// Read a timerfd's time left and interval.
    pub const TIMERFD_GETTIME: usize = 87;
    /// Set a file's access and modification times, to the nanosecond.
    pub const UTIMENSAT: usize = 88;
    /// Turn process accounting on or off.
    pub const ACCT: usize = 89;
    /// Read a thread's capability sets.
    pub const CAPGET: usize = 90;
    /// Set a thread's capability sets.
    pub const CAPSET: usize = 91;
    /// Read or set the process's execution domain.
    pub const PERSONALITY: usize = 92;
    /// Terminate the calling thread.
    pub const EXIT: usize = 93;
    /// Terminate every thread in the process.
    pub const EXIT_GROUP: usize = 94;
    /// Wait for a child to change state, without necessarily reaping it.
    pub const WAITID: usize = 95;
    /// Register the address cleared and woken on thread exit.
    pub const SET_TID_ADDRESS: usize = 96;
    /// Detach parts of the calling process's shared execution context.
    pub const UNSHARE: usize = 97;
    /// Wait on, or wake, a futex; the primitive under every musl lock.
    pub const FUTEX: usize = 98;
    /// Register the robust futex list, walked when a thread dies holding a lock.
    pub const SET_ROBUST_LIST: usize = 99;
    /// Read a thread's robust futex list.
    pub const GET_ROBUST_LIST: usize = 100;
    /// Sleep for a duration, resumable after a signal.
    pub const NANOSLEEP: usize = 101;
    /// Read an interval timer.
    pub const GETITIMER: usize = 102;
    /// Arm or disarm an interval timer.
    pub const SETITIMER: usize = 103;
    /// Load a kernel module from a buffer.
    pub const INIT_MODULE: usize = 105;
    /// Unload a kernel module.
    pub const DELETE_MODULE: usize = 106;
    /// Set a clock.
    pub const CLOCK_SETTIME: usize = 112;
    /// Read a clock.
    pub const CLOCK_GETTIME: usize = 113;
    /// Read a clock's resolution.
    pub const CLOCK_GETRES: usize = 114;
    /// Sleep against a chosen clock, optionally until an absolute time.
    pub const CLOCK_NANOSLEEP: usize = 115;
    /// Read or control the kernel log buffer.
    pub const SYSLOG: usize = 116;
    /// Set a thread's scheduling parameters.
    pub const SCHED_SETPARAM: usize = 118;
    /// Set a thread's scheduling policy and parameters.
    pub const SCHED_SETSCHEDULER: usize = 119;
    /// Read a thread's scheduling policy.
    pub const SCHED_GETSCHEDULER: usize = 120;
    /// Read a thread's scheduling parameters.
    pub const SCHED_GETPARAM: usize = 121;
    /// Set a thread's processor affinity mask.
    pub const SCHED_SETAFFINITY: usize = 122;
    /// Read a thread's processor affinity mask.
    pub const SCHED_GETAFFINITY: usize = 123;
    /// Set a thread's scheduling policy and attributes, its slice request among
    /// them (`struct sched_attr`).
    pub const SCHED_SETATTR: usize = 274;
    /// Read a thread's scheduling policy and attributes.
    pub const SCHED_GETATTR: usize = 275;
    /// Yield the processor to another runnable thread.
    pub const SCHED_YIELD: usize = 124;
    /// Report the highest priority a scheduling policy allows.
    pub const SCHED_GET_PRIORITY_MAX: usize = 125;
    /// Report the lowest priority a scheduling policy allows.
    pub const SCHED_GET_PRIORITY_MIN: usize = 126;
    /// Report a thread's round-robin time slice.
    pub const SCHED_RR_GET_INTERVAL: usize = 127;
    /// Send a signal to a process or process group.
    pub const KILL: usize = 129;
    /// Send a signal to a thread by thread identifier.
    pub const TKILL: usize = 130;
    /// Send a signal to a thread, checked against its thread group.
    pub const TGKILL: usize = 131;
    /// Install or query the alternate signal stack.
    pub const SIGALTSTACK: usize = 132;
    /// Replace the signal mask and wait for a signal.
    pub const RT_SIGSUSPEND: usize = 133;
    /// Install a signal handler.
    pub const RT_SIGACTION: usize = 134;
    /// Change the blocked signal mask.
    pub const RT_SIGPROCMASK: usize = 135;
    /// Report the blocked signals that are pending.
    pub const RT_SIGPENDING: usize = 136;
    /// Wait for one of a set of signals, with a timeout.
    pub const RT_SIGTIMEDWAIT: usize = 137;
    /// Send a signal with caller-supplied `siginfo` to a process.
    pub const RT_SIGQUEUEINFO: usize = 138;
    /// Return from a signal handler, restoring the interrupted context.
    pub const RT_SIGRETURN: usize = 139;
    /// Resume a system call interrupted by a signal handler. The kernel points
    /// a restarted call's number register here; no program issues it itself.
    pub const RESTART_SYSCALL: usize = 128;
    /// Set the nice value of a process, process group or user.
    pub const SETPRIORITY: usize = 140;
    /// Read the nice value of a process, process group or user.
    pub const GETPRIORITY: usize = 141;
    /// Reboot, halt or power off the machine.
    pub const REBOOT: usize = 142;
    /// Set the real and effective group identifiers.
    pub const SETREGID: usize = 143;
    /// Set the group identifier.
    pub const SETGID: usize = 144;
    /// Set the real and effective user identifiers.
    pub const SETREUID: usize = 145;
    /// Set the user identifier.
    pub const SETUID: usize = 146;
    /// Set the real, effective and saved user identifiers.
    pub const SETRESUID: usize = 147;
    /// Read the real, effective and saved user identifiers.
    pub const GETRESUID: usize = 148;
    /// Set the real, effective and saved group identifiers.
    pub const SETRESGID: usize = 149;
    /// Read the real, effective and saved group identifiers.
    pub const GETRESGID: usize = 150;
    /// Set the user identifier used for file access checks.
    pub const SETFSUID: usize = 151;
    /// Set the group identifier used for file access checks.
    pub const SETFSGID: usize = 152;
    /// Report the CPU time used by the process and its children.
    pub const TIMES: usize = 153;
    /// Set a process's process-group identifier.
    pub const SETPGID: usize = 154;
    /// Return a process's process-group identifier.
    pub const GETPGID: usize = 155;
    /// Return a process's session identifier.
    pub const GETSID: usize = 156;
    /// Start a new session, with the caller as its leader.
    pub const SETSID: usize = 157;
    /// Read the supplementary group list.
    pub const GETGROUPS: usize = 158;
    /// Replace the supplementary group list.
    pub const SETGROUPS: usize = 159;
    /// Report kernel name and version.
    pub const UNAME: usize = 160;
    /// Set the host name `uname` reports.
    pub const SETHOSTNAME: usize = 161;
    /// Set the NIS domain name `uname` reports.
    pub const SETDOMAINNAME: usize = 162;
    /// Read a resource limit; superseded by `prlimit64`.
    pub const GETRLIMIT: usize = 163;
    /// Set a resource limit; superseded by `prlimit64`.
    pub const SETRLIMIT: usize = 164;
    /// Report accumulated resource usage.
    pub const GETRUSAGE: usize = 165;
    /// Set the file mode creation mask.
    pub const UMASK: usize = 166;
    /// Operate on per-process control settings, such as the thread name.
    pub const PRCTL: usize = 167;
    /// Report the processor and NUMA node the caller is running on.
    pub const GETCPU: usize = 168;
    /// Read the wall clock, the obsolete predecessor of `clock_gettime`.
    pub const GETTIMEOFDAY: usize = 169;
    /// Set the wall clock, the obsolete predecessor of `clock_settime`.
    pub const SETTIMEOFDAY: usize = 170;
    /// Read or tune the system clock's discipline.
    pub const ADJTIMEX: usize = 171;
    /// Return the calling process's identifier.
    pub const GETPID: usize = 172;
    /// Return the parent process's identifier.
    pub const GETPPID: usize = 173;
    /// Return the real user identifier.
    pub const GETUID: usize = 174;
    /// Return the effective user identifier.
    pub const GETEUID: usize = 175;
    /// Return the real group identifier.
    pub const GETGID: usize = 176;
    /// Return the effective group identifier.
    pub const GETEGID: usize = 177;
    /// Return the calling thread's identifier.
    pub const GETTID: usize = 178;
    /// Report system-wide memory and load statistics.
    pub const SYSINFO: usize = 179;
    /// Create or look up a System V message queue.
    pub const MSGGET: usize = 186;
    /// Query or control a System V message queue.
    pub const MSGCTL: usize = 187;
    /// Receive a message from a System V message queue.
    pub const MSGRCV: usize = 188;
    /// Send a message to a System V message queue.
    pub const MSGSND: usize = 189;
    /// Create or look up a System V semaphore set.
    pub const SEMGET: usize = 190;
    /// Query or control a System V semaphore set.
    pub const SEMCTL: usize = 191;
    /// Operate on System V semaphores, giving up after a timeout.
    pub const SEMTIMEDOP: usize = 192;
    /// Operate on the semaphores in a System V set.
    pub const SEMOP: usize = 193;
    /// Create or look up a System V shared memory segment.
    pub const SHMGET: usize = 194;
    /// Query or control a System V shared memory segment.
    pub const SHMCTL: usize = 195;
    /// Attach a System V shared memory segment.
    pub const SHMAT: usize = 196;
    /// Detach a System V shared memory segment.
    pub const SHMDT: usize = 197;
    /// Create a socket.
    pub const SOCKET: usize = 198;
    /// Create a pair of connected sockets.
    pub const SOCKETPAIR: usize = 199;
    /// Bind a socket to a local address.
    pub const BIND: usize = 200;
    /// Mark a socket as accepting connections.
    pub const LISTEN: usize = 201;
    /// Accept a connection on a listening socket.
    pub const ACCEPT: usize = 202;
    /// Connect a socket to an address.
    pub const CONNECT: usize = 203;
    /// Read a socket's local address.
    pub const GETSOCKNAME: usize = 204;
    /// Read the address of a socket's peer.
    pub const GETPEERNAME: usize = 205;
    /// Send a message on a socket, optionally to an address.
    pub const SENDTO: usize = 206;
    /// Receive a message from a socket, with its source address.
    pub const RECVFROM: usize = 207;
    /// Set a socket option.
    pub const SETSOCKOPT: usize = 208;
    /// Read a socket option.
    pub const GETSOCKOPT: usize = 209;
    /// Shut down part or all of a full-duplex connection.
    pub const SHUTDOWN: usize = 210;
    /// Send a message with ancillary data on a socket.
    pub const SENDMSG: usize = 211;
    /// Receive a message with ancillary data from a socket.
    pub const RECVMSG: usize = 212;
    /// Ask for a range of a file to be read into the page cache ahead of use.
    pub const READAHEAD: usize = 213;
    /// Move the program break, the classic heap boundary.
    pub const BRK: usize = 214;
    /// Remove a mapping.
    pub const MUNMAP: usize = 215;
    /// Resize, and possibly move, an existing mapping.
    pub const MREMAP: usize = 216;
    /// Create a process or thread; the primitive behind `fork` and `pthread`.
    pub const CLONE: usize = 220;
    /// Replace the current process image with a program.
    pub const EXECVE: usize = 221;
    /// Map files or anonymous memory into the address space.
    pub const MMAP: usize = 222;
    /// Start swapping to a file or device.
    pub const SWAPON: usize = 224;
    /// Stop swapping to a file or device.
    pub const SWAPOFF: usize = 225;
    /// Change the protection of a mapping.
    pub const MPROTECT: usize = 226;
    /// Flush a file-backed mapping to its file.
    pub const MSYNC: usize = 227;
    /// Report which pages of a mapping are resident.
    pub const MINCORE: usize = 232;
    /// Advise the kernel about future use of a memory range.
    pub const MADVISE: usize = 233;
    /// Keep a range of pages resident.
    pub const MLOCK: usize = 228;
    /// Let a range of pages be reclaimed again.
    pub const MUNLOCK: usize = 229;
    /// Keep every page of the address space resident.
    pub const MLOCKALL: usize = 230;
    /// Let every page of the address space be reclaimed again.
    pub const MUNLOCKALL: usize = 231;
    /// Keep a range of pages resident, with flags.
    pub const MLOCK2: usize = 284;
    /// Accept a connection, with flags for the new descriptor.
    pub const ACCEPT4: usize = 242;
    /// Receive several messages in one call, each into an `mmsghdr`.
    pub const RECVMMSG: usize = 243;
    /// Wait for a child to change state, reporting resource usage.
    pub const WAIT4: usize = 260;
    /// Read and set a resource limit of any process in one call.
    pub const PRLIMIT64: usize = 261;
    /// Encode a file handle for a path; opening one back is `open_by_handle_at`.
    pub const NAME_TO_HANDLE_AT: usize = 264;
    /// Read or tune a chosen clock's discipline.
    pub const CLOCK_ADJTIME: usize = 266;
    /// Move the calling thread into an existing namespace.
    pub const SETNS: usize = 268;
    /// Send several messages in one call, each described by an `mmsghdr`.
    pub const SENDMMSG: usize = 269;
    /// Load a kernel module from a file descriptor.
    pub const FINIT_MODULE: usize = 273;
    /// Restrict the system calls a thread may make: `seccomp(2)`.
    pub const SECCOMP: usize = 277;
    /// Fill a buffer with random bytes.
    pub const GETRANDOM: usize = 278;
    /// Create an anonymous file living in memory.
    pub const MEMFD_CREATE: usize = 279;
    /// Execute a program named by a file descriptor.
    pub const EXECVEAT: usize = 281;
    /// Issue a process-wide memory barrier.
    pub const MEMBARRIER: usize = 283;
    /// Copy a range of one regular file into another inside the kernel.
    pub const COPY_FILE_RANGE: usize = 285;
    /// Stat a file with an explicit field mask and 64-bit timestamps.
    pub const STATX: usize = 291;
    /// Register a restartable sequence area.
    pub const RSEQ: usize = 293;
    /// Send a signal to the process a pidfd refers to.
    pub const PIDFD_SEND_SIGNAL: usize = 424;
    /// Make a pidfd: a descriptor for a process, readable once it has ended.
    pub const PIDFD_OPEN: usize = 434;
    /// Create a process or thread from a versioned argument structure.
    ///
    /// Numbers assigned after the generic table was frozen are the same on both
    /// architectures, which is why this matches the x86-64 value.
    pub const CLONE3: usize = 435;
    /// Open a file from a versioned argument structure.
    pub const OPENAT2: usize = 437;
    /// Check accessibility with flags, the form musl now prefers.
    pub const FACCESSAT2: usize = 439;
    /// Wait on an epoll set with a signal mask and a nanosecond timeout.
    pub const EPOLL_PWAIT2: usize = 441;
    /// Wait on up to 128 futex words at once, until one is woken: what
    /// Proton's Wine waits through for its fsync.
    pub const FUTEX_WAITV: usize = 449;

    // -- Filesystem control and extended attributes, from the generic `unistd.h` --

    /// Set an extended attribute by path, following symbolic links.
    pub const SETXATTR: usize = 5;
    /// Set an extended attribute by path, on a symbolic link itself.
    pub const LSETXATTR: usize = 6;
    /// Set an extended attribute of an open file.
    pub const FSETXATTR: usize = 7;
    /// Read an extended attribute by path, following symbolic links.
    pub const GETXATTR: usize = 8;
    /// Read an extended attribute by path, of a symbolic link itself.
    pub const LGETXATTR: usize = 9;
    /// Read an extended attribute of an open file.
    pub const FGETXATTR: usize = 10;
    /// List extended attribute names by path, following symbolic links.
    pub const LISTXATTR: usize = 11;
    /// List extended attribute names by path, of a symbolic link itself.
    pub const LLISTXATTR: usize = 12;
    /// List extended attribute names of an open file.
    pub const FLISTXATTR: usize = 13;
    /// Remove an extended attribute by path, following symbolic links.
    pub const REMOVEXATTR: usize = 14;
    /// Remove an extended attribute by path, from a symbolic link itself.
    pub const LREMOVEXATTR: usize = 15;
    /// Remove an extended attribute of an open file.
    pub const FREMOVEXATTR: usize = 16;
    /// Make another mount the root, and move the old root beneath it.
    pub const PIVOT_ROOT: usize = 41;
    /// Reserve or release storage for a range of an open file.
    pub const FALLOCATE: usize = 47;
    /// Change the calling process's root directory.
    pub const CHROOT: usize = 51;
    /// Flush the file system holding an open file.
    pub const SYNCFS: usize = 267;
}

/// System call numbers for RV64.
///
/// RISC-V uses the generic table of `include/uapi/asm-generic/unistd.h`, as
/// AArch64 does, so every number is AArch64's with two differences, which
/// `arch/riscv/include/uapi/asm/unistd.h` makes: it does not define
/// `__ARCH_WANT_RENAMEAT`, so there is no `renameat` (38), only `renameat2`;
/// and it adds two calls of its own after `__NR_arch_specific_syscall` (244).
pub mod riscv64 {
    pub use super::aarch64::{
        ACCEPT, ACCEPT4, ACCT, ADJTIMEX, BIND, BRK, CAPGET, CAPSET, CHDIR, CHROOT, CLOCK_ADJTIME,
        CLOCK_GETRES, CLOCK_GETTIME, CLOCK_NANOSLEEP, CLOCK_SETTIME, CLONE, CLONE3, CLOSE, CONNECT,
        COPY_FILE_RANGE, DELETE_MODULE, DUP, DUP3, EPOLL_CREATE1, EPOLL_CTL, EPOLL_PWAIT,
        EPOLL_PWAIT2, EVENTFD2, EXECVE, EXECVEAT, EXIT, EXIT_GROUP, FACCESSAT, FACCESSAT2,
        FALLOCATE, FCHDIR, FCHMOD, FCHMODAT, FCHOWN, FCHOWNAT, FCNTL, FDATASYNC, FGETXATTR,
        FINIT_MODULE, FLISTXATTR, FLOCK, FREMOVEXATTR, FSETXATTR, FSTAT, FSTATFS, FSYNC, FTRUNCATE,
        FUTEX, FUTEX_WAITV, GET_ROBUST_LIST, GETCPU, GETCWD, GETDENTS64, GETEGID, GETEUID, GETGID,
        GETGROUPS, GETITIMER, GETPEERNAME, GETPGID, GETPID, GETPPID, GETPRIORITY, GETRANDOM,
        GETRESGID, GETRESUID, GETRLIMIT, GETRUSAGE, GETSID, GETSOCKNAME, GETSOCKOPT, GETTID,
        GETTIMEOFDAY, GETUID, GETXATTR, INIT_MODULE, INOTIFY_ADD_WATCH, INOTIFY_INIT1,
        INOTIFY_RM_WATCH, IOCTL, IOPRIO_GET, IOPRIO_SET, KILL, LGETXATTR, LINKAT, LISTEN,
        LISTXATTR, LLISTXATTR, LREMOVEXATTR, LSEEK, LSETXATTR, MADVISE, MEMBARRIER, MEMFD_CREATE,
        MINCORE, MKDIRAT, MKNODAT, MLOCK, MLOCK2, MLOCKALL, MMAP, MOUNT, MPROTECT, MREMAP, MSGCTL,
        MSGGET, MSGRCV, MSGSND, MSYNC, MUNLOCK, MUNLOCKALL, MUNMAP, NAME_TO_HANDLE_AT, NANOSLEEP,
        NEWFSTATAT, OPENAT, OPENAT2, PERSONALITY, PIDFD_OPEN, PIDFD_SEND_SIGNAL, PIPE2, PIVOT_ROOT,
        PPOLL, PRCTL, PREAD64, PRLIMIT64, PSELECT6, PWRITE64, READ, READAHEAD, READLINKAT, READV,
        REBOOT, RECVFROM, RECVMMSG, RECVMSG, REMOVEXATTR, RENAMEAT2, RESTART_SYSCALL, RSEQ,
        RT_SIGACTION, RT_SIGPENDING, RT_SIGPROCMASK, RT_SIGQUEUEINFO, RT_SIGRETURN, RT_SIGSUSPEND,
        RT_SIGTIMEDWAIT, SCHED_GET_PRIORITY_MAX, SCHED_GET_PRIORITY_MIN, SCHED_GETAFFINITY,
        SCHED_GETATTR, SCHED_GETPARAM, SCHED_GETSCHEDULER, SCHED_RR_GET_INTERVAL,
        SCHED_SETAFFINITY, SCHED_SETATTR, SCHED_SETPARAM, SCHED_SETSCHEDULER, SCHED_YIELD, SECCOMP,
        SEMCTL, SEMGET, SEMOP, SEMTIMEDOP, SENDFILE, SENDMMSG, SENDMSG, SENDTO, SET_ROBUST_LIST,
        SET_TID_ADDRESS, SETDOMAINNAME, SETFSGID, SETFSUID, SETGID, SETGROUPS, SETHOSTNAME,
        SETITIMER, SETNS, SETPGID, SETPRIORITY, SETREGID, SETRESGID, SETRESUID, SETREUID,
        SETRLIMIT, SETSID, SETSOCKOPT, SETTIMEOFDAY, SETUID, SETXATTR, SHMAT, SHMCTL, SHMDT,
        SHMGET, SHUTDOWN, SIGALTSTACK, SIGNALFD4, SOCKET, SOCKETPAIR, SPLICE, STATFS, STATX,
        SWAPOFF, SWAPON, SYMLINKAT, SYNC, SYNCFS, SYSINFO, SYSLOG, TGKILL, TIMERFD_CREATE,
        TIMERFD_GETTIME, TIMERFD_SETTIME, TIMES, TKILL, TRUNCATE, UMASK, UMOUNT2, UNAME, UNLINKAT,
        UNSHARE, UTIMENSAT, VHANGUP, WAIT4, WAITID, WRITE, WRITEV,
    };

    /// Ask which RISC-V extensions and behaviours the processors have.
    pub const RISCV_HWPROBE: usize = 258;
    /// Make instruction fetches see the data writes before it.
    pub const RISCV_FLUSH_ICACHE: usize = 259;
}
/// System call numbers for 32-bit ARMv7-A, the EABI table.
///
/// From `arch/arm/include/uapi/asm/unistd-common.h` with `__NR_SYSCALL_BASE`
/// at zero, which is what EABI sets it to; the OABI table this replaced based
/// every number at `0x900000` and is not a target here.
///
/// # Why so many names end in `64`
///
/// This is the only 32-bit architecture Ferrix targets, and the difference is
/// not cosmetic. A register cannot carry a file offset, a file size or a
/// `time_t`, so the calls that pass one exist twice: an original that has
/// outgrown its arguments, and a replacement that splits them across two
/// registers or points at a wider structure. musl calls the replacement
/// every time, so those are the numbers a real binary arrives with.
pub mod arm;

/// System call numbers for i386, as a 32-bit program on the x86-64 kernel
/// issues them through `int $0x80`.
///
/// From `arch/x86/entry/syscalls/syscall_32.tbl`, generated from the UAPI
/// header `asm/unistd_32.h` and checked back against it. Only the calls
/// [`from_i386`] translates are here: an i386 call is mapped once its
/// handler has been read for the 32-bit widths it sees (`docs/I386.md`
/// §3.2), and a number with no constant is one nobody has read yet.
pub mod i386;

/// An architecture-neutral system call.
///
/// The kernel dispatches on this, never on a raw number, so that the two
/// numbering schemes meet in exactly one place: [`from_x86_64`] and
/// [`from_aarch64`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum Syscall {
    /// Read bytes from a file descriptor.
    Read,
    /// Write bytes to a file descriptor.
    Write,
    /// Open a file by path. x86-64, ARMv7-A and i386 only.
    Open,
    /// Create a file, or truncate it, and open it for writing. x86-64, ARMv7-A
    /// and i386 only.
    Creat,
    /// Open a file relative to a directory file descriptor.
    Openat,
    /// Open a file from a versioned argument structure.
    Openat2,
    /// Close a file descriptor.
    Close,
    /// Stat a file by path, following symlinks. x86-64 only; ARMv7-A's
    /// equivalent is [`Syscall::Stat64`].
    Stat,
    /// Stat a file by path, following symlinks, into `struct stat64`. ARMv7-A
    /// only: the 32-bit `stat` it replaced cannot express a file larger than 2
    /// GiB.
    Stat64,
    /// Stat an open file descriptor. ARMv7-A's equivalent is
    /// [`Syscall::Fstat64`].
    Fstat,
    /// Stat an open file descriptor into `struct stat64`. ARMv7-A only.
    Fstat64,
    /// Stat a file by path without following a final symlink. x86-64 only;
    /// ARMv7-A's equivalent is [`Syscall::Lstat64`].
    Lstat,
    /// Stat a file by path without following a final symlink, into `struct
    /// stat64`. ARMv7-A only.
    Lstat64,
    /// Stat a file relative to a directory file descriptor.
    Newfstatat,
    /// Stat a file relative to a directory file descriptor, into `struct stat64`.
    /// ARMv7-A's form of [`Syscall::Newfstatat`], which it cannot share because
    /// the structure written back has a different layout.
    Fstatat64,
    /// Stat a file with an explicit field mask and 64-bit timestamps.
    Statx,
    /// Wait for events on a set of file descriptors. x86-64, ARMv7-A and i386 only.
    Poll,
    /// Poll with a signal mask and a `timespec` timeout.
    Ppoll,
    /// Poll with a signal mask and a 64-bit `timespec`. ARMv7-A and i386 only: the timeout
    /// is a pair of 64-bit fields rather than the 32-bit pair [`Syscall::Ppoll`]
    /// takes on those architectures.
    PpollTime64,
    /// Wait for readiness on sets of file descriptors, with a `timeval` timeout.
    /// x86-64 and ARMv7-A only; ARMv7-A calls it `_newselect`.
    Select,
    /// Wait for readiness on descriptor sets, with a signal mask and a `timespec`.
    Pselect6,
    /// Wait for readiness on descriptor sets, with a signal mask and a 64-bit
    /// `timespec`. ARMv7-A and i386 only.
    Pselect6Time64,
    /// Reposition a file descriptor's offset.
    Lseek,
    /// Reposition a file descriptor's offset, with the offset split across two
    /// registers and the result written through a pointer. ARMv7-A and i386 only, because
    /// a 32-bit register cannot carry a 64-bit offset and the return register
    /// cannot carry one back.
    Llseek,
    /// Map files or anonymous memory into the address space.
    Mmap,
    /// Map files or anonymous memory, with the file offset counted in 4096-byte
    /// units. ARMv7-A and i386 only, and *not* interchangeable with [`Syscall::Mmap`]: the
    /// sixth argument must be multiplied by 4096 before use, and a handler that
    /// forgets maps the wrong part of the file.
    Mmap2,
    /// Change the protection of a mapping.
    Mprotect,
    /// Remove a mapping.
    Munmap,
    /// Resize, and possibly move, an existing mapping.
    Mremap,
    /// Flush a file-backed mapping to its file.
    Msync,
    /// Advise the kernel about future use of a memory range.
    Madvise,
    /// Report which pages of a mapping are resident.
    Mincore,
    /// Keep a range of pages resident.
    Mlock,
    /// Let a range of pages be reclaimed again.
    Munlock,
    /// Keep every page of the address space resident.
    Mlockall,
    /// Let every page of the address space be reclaimed again.
    Munlockall,
    /// Keep a range of pages resident, with flags.
    Mlock2,
    /// Move the program break, the classic heap boundary.
    Brk,
    /// Install a signal handler.
    RtSigaction,
    /// Change the blocked signal mask.
    RtSigprocmask,
    /// Return from a signal handler, restoring the interrupted context.
    RtSigreturn,
    /// Resume a system call the kernel interrupted to run a handler. The kernel
    /// rewrites the interrupted call's number register to this and rewinds the
    /// program counter, so the call re-enters here rather than as itself; no
    /// program ever issues it. What Linux's `restart_block` drives, for the
    /// calls that resume with a remaining time rather than from the top.
    RestartSyscall,
    /// Return from a handler installed without `SA_SIGINFO`, whose frame has
    /// no `siginfo`. ARMv7-A and i386 only: musl and glibc both point a plain handler's
    /// restorer at it there, where the 64-bit machines have only the `rt` form.
    Sigreturn,
    /// Replace the signal mask and wait for a signal.
    RtSigsuspend,
    /// Sleep until a signal arrives. x86-64, ARMv7-A and i386 only.
    Pause,
    /// Report the blocked signals that are pending.
    RtSigpending,
    /// Wait for one of a set of signals, with a timeout.
    RtSigtimedwait,
    /// Wait for one of a set of signals, with a 64-bit `timespec` timeout.
    /// ARMv7-A only.
    RtSigtimedwaitTime64,
    /// Send a signal with caller-supplied `siginfo` to a process.
    RtSigqueueinfo,
    /// Install or query the alternate signal stack.
    Sigaltstack,
    /// Device-specific control operation on a file descriptor.
    Ioctl,
    /// Read at an explicit offset, leaving the file position alone.
    Pread64,
    /// Write at an explicit offset, leaving the file position alone.
    Pwrite64,
    /// Read into several buffers in one call.
    Readv,
    /// Write from several buffers in one call.
    Writev,
    /// Check a path's accessibility for the real user. x86-64, ARMv7-A and i386 only.
    Access,
    /// Check accessibility relative to a directory file descriptor.
    Faccessat,
    /// Check accessibility with flags, the form musl now prefers.
    Faccessat2,
    /// Create a pipe, returning two file descriptors. x86-64, ARMv7-A and i386 only.
    Pipe,
    /// Create a pipe with flags.
    Pipe2,
    /// Yield the processor to another runnable thread.
    SchedYield,
    /// Duplicate a file descriptor onto the lowest free number.
    Dup,
    /// Duplicate a file descriptor onto a chosen number. x86-64, ARMv7-A and i386 only.
    Dup2,
    /// Duplicate a file descriptor onto a chosen number with flags.
    Dup3,
    /// Sleep for a duration, resumable after a signal.
    Nanosleep,
    /// Read a clock.
    ClockGettime,
    /// Read a clock into a 64-bit `timespec`. ARMv7-A and i386 only. musl has been time64
    /// since 1.2, so this, not [`Syscall::ClockGettime`], is what a current
    /// 32-bit binary calls.
    ClockGettime64,
    /// Read a clock's resolution.
    ClockGetres,
    /// Read a clock's resolution into a 64-bit `timespec`. ARMv7-A and i386 only.
    ClockGetresTime64,
    /// Sleep against a chosen clock, optionally until an absolute time.
    ClockNanosleep,
    /// Sleep against a chosen clock, with 64-bit `timespec` arguments. ARMv7-A and
    /// i386 only.
    ClockNanosleepTime64,
    /// Set the wall clock, the obsolete predecessor of `clock_settime`.
    Settimeofday,
    /// Set a clock.
    ClockSettime,
    /// Set a clock from a 64-bit `timespec`. ARMv7-A and i386 only.
    ClockSettime64,
    /// Read or tune the system clock's discipline.
    Adjtimex,
    /// Read or tune a chosen clock's discipline.
    ClockAdjtime,
    /// Read or tune a chosen clock's discipline, with 64-bit time fields.
    /// ARMv7-A only.
    ClockAdjtime64,
    /// Report the CPU time used by the process and its children.
    Times,
    /// Read an interval timer.
    Getitimer,
    /// Arm or disarm an interval timer.
    Setitimer,
    /// Arrange for `SIGALRM` after a number of seconds. x86-64 only; musl uses
    /// `setitimer` where the table lacks it.
    Alarm,
    /// Read the wall clock, the obsolete predecessor of `clock_gettime`.
    Gettimeofday,
    /// Read the wall clock in whole seconds. x86-64 only: the generic table
    /// never had it and ARM's EABI dropped it, but a static glibc on x86-64
    /// still calls it.
    Time,
    /// Return the calling process's identifier.
    Getpid,
    /// Return the parent process's identifier.
    Getppid,
    /// Return the calling thread's identifier.
    Gettid,
    /// Copy data between two file descriptors inside the kernel.
    Sendfile,
    /// Copy data between two file descriptors, with a 64-bit offset argument.
    /// The 32-bit form of [`Syscall::Sendfile`].
    Sendfile64,
    /// Move bytes between a pipe and another descriptor inside the kernel.
    Splice,
    /// Copy a range of one regular file into another inside the kernel.
    CopyFileRange,
    /// Create a socket.
    Socket,
    /// Connect a socket to an address.
    Connect,
    /// Create a pair of connected sockets.
    Socketpair,
    /// Bind a socket to a local address.
    Bind,
    /// Mark a socket as accepting connections.
    Listen,
    /// Accept a connection on a listening socket.
    Accept,
    /// i386's one entry for every socket call: a sub-call number and a
    /// pointer to its arguments as 32-bit words. i386 only; glibc there
    /// calls it for every socket operation, where musl tries the direct
    /// numbers first.
    Socketcall,
    /// Accept a connection, with flags for the new descriptor.
    Accept4,
    /// Read a socket's local address.
    Getsockname,
    /// Read the address of a socket's peer.
    Getpeername,
    /// Send a message on a socket, optionally to an address.
    Sendto,
    /// Receive a message from a socket, with its source address.
    Recvfrom,
    /// Send a message on a connected socket: `sendto` with no address.
    /// ARMv7-A only, whose EABI kept the call the generic table dropped
    /// (i386 reaches it only through `socketcall`).
    Send,
    /// Receive a message from a connected socket: `recvfrom` with no
    /// address. ARMv7-A only, as [`Syscall::Send`].
    Recv,
    /// Send a message with ancillary data on a socket.
    Sendmsg,
    /// Receive a message with ancillary data from a socket.
    Recvmsg,
    /// Send several messages in one call: `sendmsg` for each `mmsghdr`.
    Sendmmsg,
    /// Receive several messages in one call: `recvmsg` for each `mmsghdr`,
    /// with a native `timespec` timeout.
    Recvmmsg,
    /// [`Syscall::Recvmmsg`] with a 64-bit `timespec` timeout. ARMv7-A and
    /// i386 only.
    RecvmmsgTime64,
    /// Shut down part or all of a full-duplex connection.
    Shutdown,
    /// Set a socket option.
    Setsockopt,
    /// Read a socket option.
    Getsockopt,
    /// Create or look up a System V shared memory segment.
    Shmget,
    /// Attach a System V shared memory segment.
    Shmat,
    /// Detach a System V shared memory segment.
    Shmdt,
    /// Query or control a System V shared memory segment.
    Shmctl,
    /// Create or look up a System V message queue.
    Msgget,
    /// Send a message to a System V message queue.
    Msgsnd,
    /// Receive a message from a System V message queue.
    Msgrcv,
    /// Query or control a System V message queue.
    Msgctl,
    /// i386's one entry for System V IPC: an operation number, the `IPC_64`
    /// version above it, and that operation's arguments. i386 only.
    Ipc,
    /// Create or look up a System V semaphore set.
    Semget,
    /// Operate on the semaphores in a System V set.
    Semop,
    /// Query or control a System V semaphore set.
    Semctl,
    /// Operate on System V semaphores, giving up after a timeout.
    Semtimedop,
    /// Operate on System V semaphores with a 64-bit `timespec` timeout.
    /// ARMv7-A only.
    SemtimedopTime64,
    /// Create a process or thread; the primitive behind `fork` and `pthread`.
    Clone,
    /// Create a process or thread from a versioned argument structure.
    Clone3,
    /// Create a child process sharing nothing. x86-64, ARMv7-A and i386 only.
    Fork,
    /// Create a child sharing the address space, suspending the parent.
    /// x86-64, ARMv7-A and i386 only.
    Vfork,
    /// Replace the current process image with a program.
    Execve,
    /// Execute a program named by a file descriptor.
    Execveat,
    /// Terminate the calling thread.
    Exit,
    /// Terminate every thread in the process.
    ExitGroup,
    /// Wait for a child to change state, reporting resource usage.
    Wait4,
    /// Wait for a child to change state, without necessarily reaping it.
    Waitid,
    /// Send a signal to a process or process group.
    Kill,
    /// Send a signal to a thread by thread identifier.
    Tkill,
    /// Send a signal to a thread, checked against its thread group.
    Tgkill,
    /// Report kernel name and version.
    Uname,
    /// Set the host name `uname` reports.
    Sethostname,
    /// Set the NIS domain name `uname` reports.
    Setdomainname,
    /// Read or control the kernel log buffer.
    Syslog,
    /// Reboot, halt or power off the machine.
    Reboot,
    /// Read or set the process's execution domain.
    Personality,
    /// Load a kernel module from a buffer.
    InitModule,
    /// Load a kernel module from a file descriptor.
    FinitModule,
    /// Unload a kernel module.
    DeleteModule,
    /// Start swapping to a file or device.
    Swapon,
    /// Stop swapping to a file or device.
    Swapoff,
    /// Move the calling thread into an existing namespace.
    Setns,
    /// Simulate a hangup on the calling process's terminal.
    Vhangup,
    /// Turn process accounting on or off.
    Acct,
    /// Manipulate a file descriptor's flags and locks.
    Fcntl,
    /// Manipulate a file descriptor's flags and locks, with 64-bit `flock64`
    /// structures. ARMv7-A and i386 only; musl calls it for every `fcntl`, not only the
    /// locking commands.
    Fcntl64,
    /// Take or release an advisory lock on a whole open file.
    Flock,
    /// Flush a file's data and metadata to storage.
    Fsync,
    /// Flush a file's data, and only the metadata needed to read it back.
    Fdatasync,
    /// Ask for a range of a file to be read into the page cache ahead of use.
    Readahead,
    /// Flush all file systems.
    Sync,
    /// Set a file's length by path.
    Truncate,
    /// Set a file's length by path, with the length split across two registers.
    /// ARMv7-A and i386 only.
    Truncate64,
    /// Set an open file's length.
    Ftruncate,
    /// Set an open file's length, with the length split across two registers.
    /// ARMv7-A and i386 only.
    Ftruncate64,
    /// Read the current working directory into a buffer.
    Getcwd,
    /// Change the working directory by path.
    Chdir,
    /// Change the working directory to an open directory.
    Fchdir,
    /// Rename a file. x86-64, ARMv7-A and i386 only.
    Rename,
    /// Rename relative to directory file descriptors.
    Renameat,
    /// Rename with flags, such as `RENAME_NOREPLACE`.
    Renameat2,
    /// Create a directory. x86-64, ARMv7-A and i386 only.
    Mkdir,
    /// Create a directory relative to a directory file descriptor.
    Mkdirat,
    /// Create a file, device node, pipe or socket name. x86-64, ARMv7-A and i386
    /// only.
    Mknod,
    /// Create a file, device node, pipe or socket name relative to a
    /// directory file descriptor.
    Mknodat,
    /// Remove an empty directory. x86-64, ARMv7-A and i386 only.
    Rmdir,
    /// Remove a directory entry. x86-64, ARMv7-A and i386 only.
    Unlink,
    /// Remove a directory entry relative to a directory file descriptor.
    Unlinkat,
    /// Create a symbolic link. x86-64, ARMv7-A and i386 only.
    Symlink,
    /// Create a symbolic link relative to a directory file descriptor.
    Symlinkat,
    /// Create a hard link. x86-64, ARMv7-A and i386 only.
    Link,
    /// Create a hard link relative to directory file descriptors.
    Linkat,
    /// Read a symbolic link's target. x86-64, ARMv7-A and i386 only.
    Readlink,
    /// Read a symbolic link relative to a directory file descriptor.
    Readlinkat,
    /// Change a file's mode by path. x86-64, ARMv7-A and i386 only.
    Chmod,
    /// Change an open file's mode.
    Fchmod,
    /// Change a file's mode relative to a directory file descriptor.
    Fchmodat,
    /// Change a file's owner by path. x86-64, ARMv7-A and i386 only.
    Chown,
    /// Change an open file's owner.
    Fchown,
    /// Change a file's owner relative to a directory file descriptor.
    Fchownat,
    /// Change a file's owner by path without following a final symlink.
    /// x86-64, ARMv7-A and i386 only.
    Lchown,
    /// Set a file's access and modification times from two `timespec`s of
    /// this architecture's `long` width.
    Utimensat,
    /// Set a file's access and modification times from two 64-bit
    /// `timespec`s. ARMv7-A and i386 only.
    UtimensatTime64,
    /// Set the file mode creation mask.
    Umask,
    /// Read a resource limit; superseded by `prlimit64`.
    Getrlimit,
    /// Set a resource limit; superseded by `prlimit64`.
    Setrlimit,
    /// Read and set a resource limit of any process in one call.
    Prlimit64,
    /// Encode a file handle for a path.
    NameToHandleAt,
    /// Report accumulated resource usage.
    Getrusage,
    /// Report system-wide memory and load statistics.
    Sysinfo,
    /// Return the real user identifier.
    Getuid,
    /// Return the effective user identifier.
    Geteuid,
    /// Return the real group identifier.
    Getgid,
    /// Return the effective group identifier.
    Getegid,
    /// Set the user identifier.
    Setuid,
    /// Set the group identifier.
    Setgid,
    /// Read the real, effective and saved user identifiers.
    Getresuid,
    /// Read the real, effective and saved group identifiers.
    Getresgid,
    /// Set a process's process-group identifier.
    Setpgid,
    /// Return a process's process-group identifier.
    Getpgid,
    /// Read the supplementary group list.
    Getgroups,
    /// Replace the supplementary group list.
    Setgroups,
    /// Set the real and effective user identifiers.
    Setreuid,
    /// Set the real and effective group identifiers.
    Setregid,
    /// Set the real, effective and saved user identifiers.
    Setresuid,
    /// Set the real, effective and saved group identifiers.
    Setresgid,
    /// Set the user identifier used for file access checks.
    Setfsuid,
    /// Set the group identifier used for file access checks.
    Setfsgid,
    /// Read a thread's capability sets.
    Capget,
    /// Set a thread's capability sets.
    Capset,
    /// Return the calling process's process-group identifier. x86-64, ARMv7-A and i386 only.
    Getpgrp,
    /// Start a new session, with the caller as its leader.
    Setsid,
    /// Return a process's session identifier.
    Getsid,
    /// Read directory entries in the 64-bit layout.
    Getdents64,
    /// Wait on, or wake, a futex; the primitive under every musl lock.
    Futex,
    /// Wait on, or wake, a futex, with a 64-bit `timespec` timeout. ARMv7-A and i386 only,
    /// and the one a time64 musl's locks actually reach.
    FutexTime64,
    /// Wait on up to 128 futex words at once (`futex_waitv`, x86-64, i386 and
    /// AArch64): Proton's fsync.
    FutexWaitv,
    /// Register the address cleared and woken on thread exit.
    SetTidAddress,
    /// Register the robust futex list, walked when a thread dies holding a lock.
    SetRobustList,
    /// Read a thread's robust futex list.
    GetRobustList,
    /// Read a thread's processor affinity mask.
    SchedGetaffinity,
    /// Set a thread's processor affinity mask.
    SchedSetaffinity,
    /// Set a thread's scheduling policy and attributes.
    SchedSetattr,
    /// Read a thread's scheduling policy and attributes.
    SchedGetattr,
    /// Read a thread's scheduling parameters.
    SchedGetparam,
    /// Set a thread's scheduling policy and parameters.
    SchedSetscheduler,
    /// Read a thread's scheduling policy.
    SchedGetscheduler,
    /// Set a thread's scheduling parameters.
    SchedSetparam,
    /// Report the highest priority a scheduling policy allows.
    SchedGetPriorityMax,
    /// Report the lowest priority a scheduling policy allows.
    SchedGetPriorityMin,
    /// Report a thread's round-robin time slice.
    SchedRrGetInterval,
    /// Report a thread's round-robin time slice into a 64-bit `timespec`.
    /// ARMv7-A only.
    SchedRrGetIntervalTime64,
    /// Read the nice value of a process, process group or user.
    Getpriority,
    /// Set the nice value of a process, process group or user.
    Setpriority,
    /// Read a process's I/O scheduling class and priority.
    IoprioGet,
    /// Set a process's I/O scheduling class and priority.
    IoprioSet,
    /// Report the processor and NUMA node the caller is running on.
    Getcpu,
    /// Read or set an architecture register, notably `FS_BASE`. x86-64 only;
    /// ARMv7-A reaches the same effect through [`Syscall::ArmSetTls`].
    ArchPrctl,
    /// Set the thread pointer read through `TPIDRURO`. ARMv7-A only, and the
    /// reason ARM needs no [`Syscall::ArchPrctl`]: a 32-bit ARM userspace cannot
    /// write the register itself, so setting up thread-local storage is a call
    /// into the kernel.
    ArmSetTls,
    /// Install one of the calling thread's three thread-local segment
    /// descriptors from a `struct user_desc`. i386 only: its thread pointer
    /// is a segment (`docs/I386.md` §3.5).
    SetThreadArea,
    /// Read one of the calling thread's thread-local segment descriptors back
    /// as a `struct user_desc`. i386 only.
    GetThreadArea,
    /// Make a range of memory coherent between the data and instruction caches.
    /// ARMv7-A only. Unlike x86-64 and AArch64, a 32-bit ARM userspace cannot
    /// reach the cache maintenance operations, so anything that writes code — a
    /// JIT, a trampoline — has to ask the kernel.
    ArmCacheflush,
    /// Operate on per-process control settings, such as the thread name.
    Prctl,
    /// Restrict the system calls a thread may make, or ask what seccomp offers.
    Seccomp,
    /// Fill a buffer with random bytes.
    Getrandom,
    /// Create an anonymous file living in memory.
    MemfdCreate,
    /// Create an epoll set with flags.
    EpollCreate1,
    /// Add, modify or remove a file descriptor in an epoll set.
    EpollCtl,
    /// Wait for events on an epoll set. x86-64, ARMv7-A and i386 only; AArch64 has
    /// only [`Syscall::EpollPwait`].
    EpollWait,
    /// Wait on an epoll set with a signal mask.
    EpollPwait,
    /// Create an epoll set, the size a hint. x86-64, ARMv7-A and i386 only.
    EpollCreate,
    /// Wait on an epoll set with a signal mask and a `struct timespec`
    /// timeout of two 64-bit words on every architecture.
    EpollPwait2,
    /// Create an eventfd with flags.
    Eventfd2,
    /// Create an eventfd with no flags. x86-64, ARMv7-A and i386 only.
    Eventfd,
    /// Create a signalfd, or change one's mask, with flags.
    Signalfd4,
    /// Create a signalfd, or change one's mask, with no flags. x86-64, ARMv7-A
    /// and i386 only.
    Signalfd,
    /// Make an inotify instance, with no flags. x86-64, ARMv7-A and i386 only.
    InotifyInit,
    /// Make an inotify instance, with flags.
    InotifyInit1,
    /// Watch a path on an inotify instance.
    InotifyAddWatch,
    /// Remove a watch from an inotify instance.
    InotifyRmWatch,
    /// Make a pidfd for a process.
    PidfdOpen,
    /// Send a signal through a pidfd.
    PidfdSendSignal,
    /// Create a timer that expires into a descriptor.
    TimerfdCreate,
    /// Arm or disarm a timerfd, from native-width `itimerspec`s.
    TimerfdSettime,
    /// Read a timerfd's time left and interval, as a native-width
    /// `itimerspec`.
    TimerfdGettime,
    /// [`Syscall::TimerfdSettime`] with 64-bit `timespec` fields. ARMv7-A and
    /// i386 only: a time64 musl calls this, not the 32-bit form.
    TimerfdSettime64,
    /// [`Syscall::TimerfdGettime`] with 64-bit `timespec` fields. ARMv7-A and
    /// i386 only.
    TimerfdGettime64,
    /// Issue a process-wide memory barrier.
    Membarrier,
    /// Register a restartable sequence area.
    Rseq,
    /// Detach parts of the calling process's shared execution context.
    Unshare,
    /// Attach a file system.
    Mount,
    /// Detach a file system.
    Umount2,
    /// Report file system statistics by path.
    Statfs,
    /// Report file system statistics by path, into `struct statfs64`. ARMv7-A and
    /// i386 only, and it takes the structure's size as an explicit second argument,
    /// which [`Syscall::Statfs`] does not.
    Statfs64,
    /// Report file system statistics for an open file.
    Fstatfs,
    /// Report file system statistics for an open file, into `struct statfs64`.
    /// ARMv7-A and i386 only, with the same explicit size argument as
    /// [`Syscall::Statfs64`].
    Fstatfs64,
    /// Set an extended attribute by path, following symbolic links.
    Setxattr,
    /// Set an extended attribute by path, on a symbolic link itself.
    Lsetxattr,
    /// Set an extended attribute of an open file.
    Fsetxattr,
    /// Read an extended attribute by path, following symbolic links.
    Getxattr,
    /// Read an extended attribute by path, of a symbolic link itself.
    Lgetxattr,
    /// Read an extended attribute of an open file.
    Fgetxattr,
    /// List extended attribute names by path, following symbolic links.
    Listxattr,
    /// List extended attribute names by path, of a symbolic link itself.
    Llistxattr,
    /// List extended attribute names of an open file.
    Flistxattr,
    /// Remove an extended attribute by path, following symbolic links.
    Removexattr,
    /// Remove an extended attribute by path, from a symbolic link itself.
    Lremovexattr,
    /// Remove an extended attribute of an open file.
    Fremovexattr,
    /// Make another mount the root, and move the old root beneath it.
    PivotRoot,
    /// Reserve or release storage for a range of an open file.
    Fallocate,
    /// Change the calling process's root directory.
    Chroot,
    /// Flush the file system holding an open file.
    Syncfs,
}

/// One past the highest number [`from_x86_64`] translates.
///
/// A number at or above it is `ENOSYS` without asking the table. The kernel
/// bounds a program's number by it *before* the table is asked, and clamps it
/// so that a mispredicted bound cannot steer the table's own lookup -- a jump
/// table indexed by the number, once the compiler is done with the match --
/// past its end (Spectre variant 1). A host test holds it to the table: no
/// number at or above it translates, and the one below it does.
pub const X86_64_END: usize = x86_64::FUTEX_WAITV + 1;

/// One past the highest number [`from_aarch64`] translates. As
/// [`X86_64_END`].
pub const AARCH64_END: usize = aarch64::FUTEX_WAITV + 1;

/// One past the highest number [`from_arm`] translates in the shared EABI
/// table. The ARM-private calls above [`arm::ARM_PRIVATE_BASE`] are bounded
/// by [`ARM_PRIVATE_END`] instead. As [`X86_64_END`].
pub const ARM_END: usize = 442;

/// One past the highest ARM-private number [`from_arm`] translates.
pub const ARM_PRIVATE_END: usize = arm::ARM_SET_TLS + 1;

/// One past the highest number [`from_i386`] translates. As
/// [`X86_64_END`], and it moves up as calls are mapped.
pub const I386_END: usize = i386::FUTEX_WAITV + 1;

// Group by the ABIs that agree on a constant's meaning, never by its
// number. Each decoder uses only its own constants. Ask every applicable
// group even for out-of-order calls (e.g. generic socket at 198).
//
// Each group expands to a match over the caller's ABI constants. No
// runtime ABI selector or additional table index is needed.
macro_rules! syscall_group {
    ($name:ident { $($number:ident => $variant:ident,)+ }) => {
        macro_rules! $name {
            ($abi:ident, $nr:expr) => {
                match $nr {
                    $($abi::$number => Some(Syscall::$variant),)+
                    _ => None,
                }
            };
        }
    };
}

syscall_group! { common {
    ACCEPT4 => Accept4,
    ADJTIMEX => Adjtimex,
    BIND => Bind,
    BRK => Brk,
    CAPGET => Capget,
    CAPSET => Capset,
    CHDIR => Chdir,
    CHROOT => Chroot,
    CLOCK_ADJTIME => ClockAdjtime,
    CLOCK_GETRES => ClockGetres,
    CLOCK_GETTIME => ClockGettime,
    CLOCK_NANOSLEEP => ClockNanosleep,
    CLOCK_SETTIME => ClockSettime,
    CLONE => Clone,
    CLOSE => Close,
    CONNECT => Connect,
    COPY_FILE_RANGE => CopyFileRange,
    DUP => Dup,
    DUP3 => Dup3,
    EPOLL_CREATE1 => EpollCreate1,
    EPOLL_CTL => EpollCtl,
    EPOLL_PWAIT => EpollPwait,
    EPOLL_PWAIT2 => EpollPwait2,
    EVENTFD2 => Eventfd2,
    EXECVE => Execve,
    EXECVEAT => Execveat,
    EXIT => Exit,
    EXIT_GROUP => ExitGroup,
    FACCESSAT => Faccessat,
    FACCESSAT2 => Faccessat2,
    FALLOCATE => Fallocate,
    FCHDIR => Fchdir,
    FCHMOD => Fchmod,
    FCHMODAT => Fchmodat,
    FCHOWNAT => Fchownat,
    FCNTL => Fcntl,
    FDATASYNC => Fdatasync,
    FGETXATTR => Fgetxattr,
    FLISTXATTR => Flistxattr,
    FLOCK => Flock,
    FREMOVEXATTR => Fremovexattr,
    FSETXATTR => Fsetxattr,
    FSYNC => Fsync,
    FTRUNCATE => Ftruncate,
    FUTEX => Futex,
    GETCPU => Getcpu,
    GETCWD => Getcwd,
    GETDENTS64 => Getdents64,
    GETPEERNAME => Getpeername,
    GETPGID => Getpgid,
    GETPID => Getpid,
    GETPPID => Getppid,
    GETPRIORITY => Getpriority,
    GETRANDOM => Getrandom,
    GETRUSAGE => Getrusage,
    GETSID => Getsid,
    GETSOCKNAME => Getsockname,
    GETSOCKOPT => Getsockopt,
    GETTID => Gettid,
    GETTIMEOFDAY => Gettimeofday,
    GETXATTR => Getxattr,
    GET_ROBUST_LIST => GetRobustList,
    INOTIFY_ADD_WATCH => InotifyAddWatch,
    INOTIFY_INIT1 => InotifyInit1,
    INOTIFY_RM_WATCH => InotifyRmWatch,
    IOCTL => Ioctl,
    KILL => Kill,
    LGETXATTR => Lgetxattr,
    LINKAT => Linkat,
    LISTEN => Listen,
    LISTXATTR => Listxattr,
    LLISTXATTR => Llistxattr,
    LREMOVEXATTR => Lremovexattr,
    LSEEK => Lseek,
    LSETXATTR => Lsetxattr,
    MADVISE => Madvise,
    MEMBARRIER => Membarrier,
    MEMFD_CREATE => MemfdCreate,
    MINCORE => Mincore,
    MKDIRAT => Mkdirat,
    MKNODAT => Mknodat,
    MLOCK => Mlock,
    MLOCK2 => Mlock2,
    MLOCKALL => Mlockall,
    MOUNT => Mount,
    MPROTECT => Mprotect,
    MREMAP => Mremap,
    MSYNC => Msync,
    MUNLOCK => Munlock,
    MUNLOCKALL => Munlockall,
    MUNMAP => Munmap,
    NAME_TO_HANDLE_AT => NameToHandleAt,
    NANOSLEEP => Nanosleep,
    OPENAT => Openat,
    OPENAT2 => Openat2,
    PIDFD_OPEN => PidfdOpen,
    PIPE2 => Pipe2,
    PIVOT_ROOT => PivotRoot,
    PPOLL => Ppoll,
    PRCTL => Prctl,
    PREAD64 => Pread64,
    PRLIMIT64 => Prlimit64,
    PSELECT6 => Pselect6,
    PWRITE64 => Pwrite64,
    READ => Read,
    READAHEAD => Readahead,
    READLINKAT => Readlinkat,
    READV => Readv,
    REBOOT => Reboot,
    RECVFROM => Recvfrom,
    RECVMMSG => Recvmmsg,
    RECVMSG => Recvmsg,
    REMOVEXATTR => Removexattr,
    RENAMEAT => Renameat,
    RENAMEAT2 => Renameat2,
    RESTART_SYSCALL => RestartSyscall,
    RSEQ => Rseq,
    RT_SIGACTION => RtSigaction,
    RT_SIGPENDING => RtSigpending,
    RT_SIGPROCMASK => RtSigprocmask,
    RT_SIGRETURN => RtSigreturn,
    RT_SIGSUSPEND => RtSigsuspend,
    SCHED_GETAFFINITY => SchedGetaffinity,
    SCHED_GETATTR => SchedGetattr,
    SCHED_GETPARAM => SchedGetparam,
    SCHED_GETSCHEDULER => SchedGetscheduler,
    SCHED_GET_PRIORITY_MAX => SchedGetPriorityMax,
    SCHED_GET_PRIORITY_MIN => SchedGetPriorityMin,
    SCHED_SETAFFINITY => SchedSetaffinity,
    SCHED_SETATTR => SchedSetattr,
    SCHED_SETPARAM => SchedSetparam,
    SCHED_SETSCHEDULER => SchedSetscheduler,
    SCHED_YIELD => SchedYield,
    SECCOMP => Seccomp,
    SEMCTL => Semctl,
    SEMGET => Semget,
    SENDMMSG => Sendmmsg,
    SENDMSG => Sendmsg,
    SENDTO => Sendto,
    SETDOMAINNAME => Setdomainname,
    SETHOSTNAME => Sethostname,
    SETNS => Setns,
    SETPGID => Setpgid,
    SETPRIORITY => Setpriority,
    SETRLIMIT => Setrlimit,
    SETSID => Setsid,
    SETSOCKOPT => Setsockopt,
    SETTIMEOFDAY => Settimeofday,
    SETXATTR => Setxattr,
    SET_ROBUST_LIST => SetRobustList,
    SET_TID_ADDRESS => SetTidAddress,
    SHMAT => Shmat,
    SHMCTL => Shmctl,
    SHMDT => Shmdt,
    SHMGET => Shmget,
    SHUTDOWN => Shutdown,
    SIGALTSTACK => Sigaltstack,
    SIGNALFD4 => Signalfd4,
    SOCKET => Socket,
    SOCKETPAIR => Socketpair,
    SPLICE => Splice,
    STATX => Statx,
    SYMLINKAT => Symlinkat,
    SYNC => Sync,
    SYNCFS => Syncfs,
    SYSINFO => Sysinfo,
    SYSLOG => Syslog,
    TGKILL => Tgkill,
    TIMERFD_CREATE => TimerfdCreate,
    TIMERFD_GETTIME => TimerfdGettime,
    TIMERFD_SETTIME => TimerfdSettime,
    TIMES => Times,
    TKILL => Tkill,
    TRUNCATE => Truncate,
    UMASK => Umask,
    UMOUNT2 => Umount2,
    UNAME => Uname,
    UNLINKAT => Unlinkat,
    UNSHARE => Unshare,
    UTIMENSAT => Utimensat,
    WAIT4 => Wait4,
    WAITID => Waitid,
    WRITE => Write,
    WRITEV => Writev,
} }

syscall_group! { wide {
    FCHOWN => Fchown,
    FSTAT => Fstat,
    FSTATFS => Fstatfs,
    GETEGID => Getegid,
    GETEUID => Geteuid,
    GETGID => Getgid,
    GETGROUPS => Getgroups,
    GETRESGID => Getresgid,
    GETRESUID => Getresuid,
    GETRLIMIT => Getrlimit,
    GETUID => Getuid,
    MMAP => Mmap,
    NEWFSTATAT => Newfstatat,
    SENDFILE => Sendfile,
    SETFSGID => Setfsgid,
    SETFSUID => Setfsuid,
    SETGID => Setgid,
    SETGROUPS => Setgroups,
    SETREGID => Setregid,
    SETRESGID => Setresgid,
    SETRESUID => Setresuid,
    SETREUID => Setreuid,
    SETUID => Setuid,
    STATFS => Statfs,
} }

syscall_group! { narrow {
    CHOWN32 => Chown,
    CLOCK_ADJTIME64 => ClockAdjtime64,
    CLOCK_GETRES_TIME64 => ClockGetresTime64,
    CLOCK_GETTIME64 => ClockGettime64,
    CLOCK_NANOSLEEP_TIME64 => ClockNanosleepTime64,
    CLOCK_SETTIME64 => ClockSettime64,
    FCHOWN32 => Fchown,
    FCNTL64 => Fcntl64,
    FSTAT64 => Fstat64,
    FSTATAT64 => Fstatat64,
    FSTATFS64 => Fstatfs64,
    FTRUNCATE64 => Ftruncate64,
    FUTEX_TIME64 => FutexTime64,
    GETEGID32 => Getegid,
    GETEUID32 => Geteuid,
    GETGID32 => Getgid,
    GETGROUPS32 => Getgroups,
    GETRESGID32 => Getresgid,
    GETRESUID32 => Getresuid,
    GETUID32 => Getuid,
    LCHOWN32 => Lchown,
    LLSEEK => Llseek,
    LSTAT64 => Lstat64,
    MMAP2 => Mmap2,
    NEWSELECT => Select,
    PPOLL_TIME64 => PpollTime64,
    PSELECT6_TIME64 => Pselect6Time64,
    RECVMMSG_TIME64 => RecvmmsgTime64,
    SEMTIMEDOP_TIME64 => SemtimedopTime64,
    SENDFILE64 => Sendfile64,
    SETFSGID32 => Setfsgid,
    SETFSUID32 => Setfsuid,
    SETGID32 => Setgid,
    SETGROUPS32 => Setgroups,
    SETREGID32 => Setregid,
    SETRESGID32 => Setresgid,
    SETRESUID32 => Setresuid,
    SETREUID32 => Setreuid,
    SETUID32 => Setuid,
    SIGRETURN => Sigreturn,
    STAT64 => Stat64,
    STATFS64 => Statfs64,
    TIMERFD_GETTIME64 => TimerfdGettime64,
    TIMERFD_SETTIME64 => TimerfdSettime64,
    TRUNCATE64 => Truncate64,
    UGETRLIMIT => Getrlimit,
    UTIMENSAT_TIME64 => UtimensatTime64,
} }

syscall_group! { legacy {
    ACCESS => Access,
    CHMOD => Chmod,
    CREAT => Creat,
    DUP2 => Dup2,
    EPOLL_CREATE => EpollCreate,
    EPOLL_WAIT => EpollWait,
    EVENTFD => Eventfd,
    FORK => Fork,
    GETPGRP => Getpgrp,
    INOTIFY_INIT => InotifyInit,
    LINK => Link,
    MKDIR => Mkdir,
    MKNOD => Mknod,
    OPEN => Open,
    PAUSE => Pause,
    PIPE => Pipe,
    POLL => Poll,
    READLINK => Readlink,
    RENAME => Rename,
    RMDIR => Rmdir,
    SIGNALFD => Signalfd,
    SYMLINK => Symlink,
    UNLINK => Unlink,
    VFORK => Vfork,
} }

syscall_group! { except_i386 {
    ACCEPT => Accept,
    ACCT => Acct,
    CLONE3 => Clone3,
    DELETE_MODULE => DeleteModule,
    FINIT_MODULE => FinitModule,
    GETITIMER => Getitimer,
    INIT_MODULE => InitModule,
    IOPRIO_GET => IoprioGet,
    IOPRIO_SET => IoprioSet,
    MSGCTL => Msgctl,
    MSGGET => Msgget,
    MSGRCV => Msgrcv,
    MSGSND => Msgsnd,
    PERSONALITY => Personality,
    PIDFD_SEND_SIGNAL => PidfdSendSignal,
    RT_SIGQUEUEINFO => RtSigqueueinfo,
    RT_SIGTIMEDWAIT => RtSigtimedwait,
    SCHED_RR_GET_INTERVAL => SchedRrGetInterval,
    SEMOP => Semop,
    SEMTIMEDOP => Semtimedop,
    SETITIMER => Setitimer,
    SWAPOFF => Swapoff,
    SWAPON => Swapon,
    VHANGUP => Vhangup,
} }

/// Translate an x86-64 system call number.
///
/// Returns [`None`] for a number this crate does not know, which the caller
/// reports as `ENOSYS`.
#[must_use]
pub fn from_x86_64(nr: usize) -> Option<Syscall> {
    common!(x86_64, nr)
        .or(wide!(x86_64, nr))
        .or(legacy!(x86_64, nr))
        .or(except_i386!(x86_64, nr))
        .or(match nr {
            x86_64::ALARM => Some(Syscall::Alarm),
            x86_64::ARCH_PRCTL => Some(Syscall::ArchPrctl),
            x86_64::CHOWN => Some(Syscall::Chown),
            x86_64::FUTEX_WAITV => Some(Syscall::FutexWaitv),
            x86_64::LCHOWN => Some(Syscall::Lchown),
            x86_64::LSTAT => Some(Syscall::Lstat),
            x86_64::SELECT => Some(Syscall::Select),
            x86_64::STAT => Some(Syscall::Stat),
            x86_64::TIME => Some(Syscall::Time),
            _ => None,
        })
}

/// Translate an AArch64 system call number.
///
/// Returns [`None`] both for a number this crate does not know and for one the
/// generic table never assigned, which is the same answer: `ENOSYS`.
#[must_use]
pub fn from_aarch64(nr: usize) -> Option<Syscall> {
    common!(aarch64, nr)
        .or(wide!(aarch64, nr))
        .or(except_i386!(aarch64, nr))
        .or(match nr {
            aarch64::FUTEX_WAITV => Some(Syscall::FutexWaitv),
            _ => None,
        })
}

/// Translate an RV64 system call number: AArch64's, since both use the
/// generic table, but for `renameat`, which RV64's table does not have
/// ([`riscv64`]). Its own two calls have no [`Syscall`] yet and answer
/// `ENOSYS`, as an unknown number does.
#[must_use]
pub fn from_riscv64(nr: usize) -> Option<Syscall> {
    if nr == aarch64::RENAMEAT {
        return None;
    }
    from_aarch64(nr)
}

/// Translate a 32-bit ARMv7-A (EABI) system call number.
///
/// Returns [`None`] for a number this crate does not know, which the caller
/// reports as `ENOSYS`.
#[must_use]
pub fn from_arm(nr: usize) -> Option<Syscall> {
    common!(arm, nr)
        .or(narrow!(arm, nr))
        .or(legacy!(arm, nr))
        .or(except_i386!(arm, nr))
        .or(match nr {
            arm::ARM_CACHEFLUSH => Some(Syscall::ArmCacheflush),
            arm::ARM_SET_TLS => Some(Syscall::ArmSetTls),
            arm::RECV => Some(Syscall::Recv),
            arm::RT_SIGTIMEDWAIT_TIME64 => Some(Syscall::RtSigtimedwaitTime64),
            arm::SCHED_RR_GET_INTERVAL_TIME64 => Some(Syscall::SchedRrGetIntervalTime64),
            arm::SEND => Some(Syscall::Send),
            _ => None,
        })
}

/// Translate an i386 system call number: a 32-bit program's, or any
/// program's `int $0x80`.
///
/// Returns [`None`] for a number this crate does not translate, which the
/// caller reports as `ENOSYS`. That includes most of the table, on purpose:
/// the kernel is 64-bit and the caller is not, so a handler that reads a
/// `long`, a pointer inside a structure or a 64-bit register pair in its own
/// widths would misread an i386 call silently. A call is mapped here only
/// once its handler has been read for that (`docs/I386.md` §3.2).
#[must_use]
pub fn from_i386(nr: usize) -> Option<Syscall> {
    common!(i386, nr)
        .or(narrow!(i386, nr))
        .or(legacy!(i386, nr))
        .or(match nr {
            i386::ALARM => Some(Syscall::Alarm),
            i386::FUTEX_WAITV => Some(Syscall::FutexWaitv),
            i386::GET_THREAD_AREA => Some(Syscall::GetThreadArea),
            i386::IPC => Some(Syscall::Ipc),
            i386::SET_THREAD_AREA => Some(Syscall::SetThreadArea),
            i386::SOCKETCALL => Some(Syscall::Socketcall),
            i386::TIME => Some(Syscall::Time),
            _ => None,
        })
}
