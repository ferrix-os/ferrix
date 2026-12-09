/*
 * rig: the game path's rig programs that are not the frame recorder
 * (docs/GAME-PATH.md §2.4, stage 24's R3). One static binary, the same
 * on the Linux guest and on Ferrix, so that nothing is measured with one
 * tool on one system and another on the other.
 *
 *   rig cpus                       how many processors /proc/stat lists
 *   rig busy SECONDS               each processor's busy share over SECONDS,
 *                                  of the time it ran (steal apart)
 *   rig wake [-i US] [-n COUNT] [-d US]
 *                                  M5/M9: sleep to an absolute CLOCK_MONOTONIC
 *                                  time every US microseconds (1000), COUNT
 *                                  times (10000), and report the overshoot;
 *                                  -d spins US more after each wake-up before
 *                                  the clock is read (the negative control)
 *   rig hold [PERCENT]             hold memory until PERCENT (80) of it is in
 *                                  use, and keep it there until killed
 *   rig spawn COUNT [LIVE] [MS] [THREADS]
 *                                  start COUNT processes (fork and exec of
 *                                  `rig nap MS`, or with THREADS of `rig threads
 *                                  THREADS 0`), at most LIVE (1) at once, and say
 *                                  the first start refused, with its errno
 *   rig nap [MS] [PIDFILE]         sleep MS (0) milliseconds and exit 0; with
 *                                  PIDFILE, write its pid there and say it first
 *   rig threads N [JOIN]           start N threads that sleep 50 ms, and exit
 *                                  with them asleep, or join them if JOIN is 1
 *   rig anonhog                    anonymous memory 16 MiB at a time, every page
 *                                  written, until the OOM kill (each hog says
 *                                  `hog: pid N` first)
 *   rig shmhog [MIB] [2]           /dev/shm files of MIB (25) MiB, mapped, written
 *                                  and kept, until refused; with 2 a child maps each too
 *   rig sysvhog [MIB]              SysV segments of MIB (25) MiB, attached, written,
 *                                  kept and not removed, until refused
 *   rig mixhog [N]                 N (8) /dev/shm files of 25 MiB kept, then
 *                                  anonymous memory until the OOM kill
 *   rig shmmap NAME [MS]           map /dev/shm/NAME and hold it MS (forever) ms
 *   rig shmcount                   how many files /dev/shm holds, and MemAvailable
 *   rig alive PID|PIDFILE          whether process PID (or the one PIDFILE names)
 *                                  still lives
 *   rig shmloop N [MIB]            N /dev/shm files made, mapped, written, unmapped
 *                                  and unlinked: the memory must come back
 *   rig futex N                    a shared futex word in a /dev/shm file two
 *                                  processes map at different addresses, N wakes
 *   rig take MIB                   map MIB MiB of anonymous memory 16 MiB at a
 *                                  time, write every page, read every page
 *                                  back, and exit: a game's working set
 *   rig write DIRECTORY [MIB]      stream MIB (1024) MiB to DIRECTORY/rig-write.bin,
 *                                  fsync, start again, until killed
 *   rig launch PROGRAM [ARGS...]   M6: run PROGRAM and report, from just
 *                                  before its exec, the preload library's
 *                                  constructor and its first swap's return
 *   rig fake-game [MS]             a stand-in for a game under `rig launch`:
 *                                  reports a constructor at once and a first
 *                                  swap MS (0) milliseconds later
 *
 * The launch protocol, which the frame recorder's preload library (R1)
 * implements: `rig launch` passes RIG_LAUNCH_FD, the write end of a pipe,
 * and RIG_LAUNCH_T0_NS, CLOCK_MONOTONIC in nanoseconds just before the
 * exec. The library takes CLOCK_MONOTONIC in its constructor and again when
 * the first swap returns, and writes one line to that descriptor,
 *
 *   ctor <ns> swap <ns>\n
 *
 * then closes it. Without RIG_LAUNCH_FD in its environment it writes
 * nothing. Every line `rig` prints for a gate to read starts with the
 * subcommand's name and a colon.
 *
 * Build: cc -O2 -static -o rig rig.c
 */
#define _GNU_SOURCE
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/shm.h>
#include <sys/ipc.h>
#include <linux/futex.h>
#include <sys/syscall.h>
#include <sys/stat.h>
#include <sys/types.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

#define MAX_CPUS 256

static int64_t now_ns(void)
{
	struct timespec t;
	clock_gettime(CLOCK_MONOTONIC, &t);
	return (int64_t)t.tv_sec * 1000000000 + t.tv_nsec;
}

/* One processor's ticks: busy (everything but idle, iowait and steal),
 * the whole, and steal. */
struct ticks {
	unsigned long long busy, total, steal;
};

/* Read /proc/stat's cpuN lines into `out`; returns how many. */
static int read_stat(struct ticks *out)
{
	FILE *f = fopen("/proc/stat", "r");
	char line[512];
	int n = 0;
	if (!f) {
		perror("rig: /proc/stat");
		exit(2);
	}
	while (fgets(line, sizeof line, f) && n < MAX_CPUS) {
		unsigned long long v[10] = { 0 };
		int cpu;
		if (strncmp(line, "cpu", 3) != 0 || line[3] < '0' || line[3] > '9')
			continue;
		if (sscanf(line, "cpu%d %llu %llu %llu %llu %llu %llu %llu %llu", &cpu, &v[0],
			   &v[1], &v[2], &v[3], &v[4], &v[5], &v[6], &v[7]) < 5)
			continue;
		/* user nice system idle iowait irq softirq steal; guest and
		 * guest_nice are already in user and nice. */
		out[n].total = v[0] + v[1] + v[2] + v[3] + v[4] + v[5] + v[6] + v[7];
		out[n].busy = v[0] + v[1] + v[2] + v[5] + v[6];
		out[n].steal = v[7];
		n++;
	}
	fclose(f);
	return n;
}

static int cmd_cpus(void)
{
	struct ticks t[MAX_CPUS];
	printf("%d\n", read_stat(t));
	return 0;
}

static int cmd_busy(int argc, char **argv)
{
	struct ticks a[MAX_CPUS], b[MAX_CPUS];
	int seconds = argc > 2 ? atoi(argv[2]) : 10;
	int n = read_stat(a);
	double min = 101, sum = 0;
	int min_cpu = -1;
	sleep(seconds > 0 ? seconds : 10);
	if (read_stat(b) != n) {
		fprintf(stderr, "rig: the processor count changed\n");
		return 1;
	}
	for (int i = 0; i < n; i++) {
		unsigned long long total = b[i].total - a[i].total;
		unsigned long long busy = b[i].busy - a[i].busy;
		unsigned long long steal = b[i].steal - a[i].steal;
		/* Of the time the processor ran: steal is the host's, not
		 * the load's, and is printed beside the share. */
		double share = total > steal ? 100.0 * busy / (total - steal) : 0;
		printf("busy: cpu%d %.1f%% of %llu ticks, steal %llu\n", i, share, total, steal);
		if (share < min) {
			min = share;
			min_cpu = i;
		}
		sum += share;
	}
	printf("busy: %d processors over %d s, lowest %.1f%% (cpu%d), mean %.1f%%\n", n, seconds,
	       min, min_cpu, n ? sum / n : 0);
	return 0;
}

static int compare(const void *a, const void *b)
{
	int64_t x = *(const int64_t *)a, y = *(const int64_t *)b;
	return x < y ? -1 : x > y;
}

/* The value at percentile p (0 to 100) of n sorted samples. */
static int64_t at(const int64_t *sorted, long n, double p)
{
	long i = (long)(p / 100.0 * (double)(n - 1) + 0.5);
	return sorted[i < n ? i : n - 1];
}

static int cmd_wake(int argc, char **argv)
{
	long interval_us = 1000, count = 10000, delay_us = 0;
	int64_t *over;
	struct timespec next;
	int opt;
	optind = 2;
	while ((opt = getopt(argc, argv, "i:n:d:")) != -1) {
		switch (opt) {
		case 'i': interval_us = atol(optarg); break;
		case 'n': count = atol(optarg); break;
		case 'd': delay_us = atol(optarg); break;
		default: return 2;
		}
	}
	if (interval_us <= 0 || count <= 0 || delay_us < 0)
		return 2;
	over = calloc((size_t)count, sizeof *over);
	if (!over)
		return 1;
	clock_gettime(CLOCK_MONOTONIC, &next);
	for (long i = 0; i < count; i++) {
		int64_t target, woke;
		next.tv_nsec += interval_us * 1000;
		while (next.tv_nsec >= 1000000000) {
			next.tv_nsec -= 1000000000;
			next.tv_sec++;
		}
		while (clock_nanosleep(CLOCK_MONOTONIC, TIMER_ABSTIME, &next, NULL) == EINTR)
			;
		if (delay_us) {
			int64_t until = now_ns() + delay_us * 1000;
			while (now_ns() < until)
				;
		}
		woke = now_ns();
		target = (int64_t)next.tv_sec * 1000000000 + next.tv_nsec;
		over[i] = woke - target;
		/* Cyclictest's rule: a wake-up later than a whole period
		 * starts the schedule again from now instead of firing the
		 * missed ones back to back. */
		if (over[i] > interval_us * 1000) {
			next.tv_sec = woke / 1000000000;
			next.tv_nsec = woke % 1000000000;
		}
	}
	qsort(over, (size_t)count, sizeof *over, compare);
	printf("wake: %ld sleeps of %ld us to an absolute CLOCK_MONOTONIC time%s\n", count,
	       interval_us, delay_us ? " (with a spin after each)" : "");
	printf("wake: overshoot us min %.1f median %.1f p99 %.1f p99.9 %.1f p99.99 %.1f max %.1f\n",
	       over[0] / 1e3, at(over, count, 50) / 1e3, at(over, count, 99) / 1e3,
	       at(over, count, 99.9) / 1e3, at(over, count, 99.99) / 1e3,
	       over[count - 1] / 1e3);
	free(over);
	return 0;
}

/* MemTotal and MemAvailable from /proc/meminfo, in KiB. */
static int meminfo(long long *total, long long *available)
{
	FILE *f = fopen("/proc/meminfo", "r");
	char line[256];
	*total = *available = -1;
	if (!f)
		return -1;
	while (fgets(line, sizeof line, f)) {
		sscanf(line, "MemTotal: %lld", total);
		sscanf(line, "MemAvailable: %lld", available);
	}
	fclose(f);
	return *total > 0 && *available >= 0 ? 0 : -1;
}

static int cmd_hold(int argc, char **argv)
{
	int percent = argc > 2 ? atoi(argv[2]) : 80;
	const size_t chunk = 16u << 20;
	long long held = 0;
	int said = 0;
	if (percent <= 0 || percent >= 100)
		return 2;
	for (;;) {
		long long total, available;
		if (meminfo(&total, &available) != 0) {
			fprintf(stderr, "rig: /proc/meminfo has no MemTotal or MemAvailable\n");
			return 1;
		}
		if ((total - available) * 100 < total * percent) {
			char *p = mmap(NULL, chunk, PROT_READ | PROT_WRITE,
				       MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
			if (p == MAP_FAILED) {
				sleep(1);
				continue;
			}
			/* Distinct bytes, so that no page is shared or
			 * compressed away. */
			for (size_t i = 0; i < chunk; i += 4096)
				memset(p + i, (int)(i >> 12) | 1, 4096);
			held += chunk >> 20;
			said = 0;
			continue;
		}
		if (!said) {
			printf("hold: %lld MiB held, %lld%% of %lld MiB in use\n", held,
			       (total - available) * 100 / total, total >> 10);
			fflush(stdout);
			said = 1;
		}
		sleep(1);
	}
}

/* The byte page `page` of chunk `chunk` is written with: never zero, and
 * different from its neighbours', so a page lost or swapped reads wrong. */
static int take_byte(long chunk, size_t page)
{
	return (int)(((unsigned long)chunk * 4099u + page) % 255u) + 1;
}

static int cmd_take(int argc, char **argv)
{
	long mib = argc > 2 ? atol(argv[2]) : 0;
	const size_t chunk = 16u << 20;
	long chunks, done, wrong = 0;
	char **held;
	long long total, available;
	if (mib <= 0)
		return 2;
	chunks = (mib + 15) / 16;
	held = calloc((size_t)chunks, sizeof *held);
	if (!held)
		return 1;
	for (done = 0; done < chunks; done++) {
		char *p = mmap(NULL, chunk, PROT_READ | PROT_WRITE,
			       MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
		if (p == MAP_FAILED) {
			printf("take: refused at %ld MiB of %ld: %s\n", done * 16, chunks * 16,
			       strerror(errno));
			return 1;
		}
		for (size_t i = 0; i < chunk; i += 4096)
			memset(p + i, take_byte(done, i >> 12), 4096);
		held[done] = p;
		if ((done + 1) % 64 == 0)
			printf("take: %ld MiB written\n", (done + 1) * 16);
	}
	for (done = 0; done < chunks; done++)
		for (size_t i = 0; i < chunk; i += 4096)
			if (held[done][i] != (char)take_byte(done, i >> 12) ||
			    held[done][i + 4095] != (char)take_byte(done, i >> 12))
				wrong++;
	if (meminfo(&total, &available) == 0)
		printf("take: MemTotal %lld KiB, MemAvailable %lld KiB\n", total, available);
	printf("take: %ld MiB held, every page written and read back, %ld wrong\n",
	       chunks * 16, wrong);
	return wrong ? 1 : 0;
}

static void *threads_sleeper(void *arg)
{
	struct timespec pause = { 0, 50 * 1000000 };
	(void)arg;
	nanosleep(&pause, NULL);
	return NULL;
}

/* rig threads N [JOIN]: start N threads that sleep 50 ms; join them if JOIN is 1,
 * else exit with them still asleep (exit_group ends them). */
static int cmd_threads(int argc, char **argv)
{
	long n = argc > 2 ? atol(argv[2]) : 4;
	int join = argc > 3 && atoi(argv[3]) == 1;
	pthread_t ids[64];
	if (n < 1 || n > 64)
		return 2;
	for (long i = 0; i < n; i++)
		if (pthread_create(&ids[i], NULL, threads_sleeper, NULL) != 0)
			return 3;
	if (join)
		for (long i = 0; i < n; i++)
			pthread_join(ids[i], NULL);
	return 0;
}

/* rig shmloop N MIB: N times make a /dev/shm segment of MIB MiB, map it shared,
 * write every page, unmap, unlink and close it: memory must come back. */
static int cmd_shmloop(int argc, char **argv)
{
	long n = argc > 2 ? atol(argv[2]) : 100;
	long mib = argc > 3 ? atol(argv[3]) : 25;
	mkdir("/dev/shm", 01777);
	size_t bytes = (size_t)mib << 20;
	long long total, before = -1, after = -1;
	char name[64];
	meminfo(&total, &before);
	for (long i = 0; i < n; i++) {
		snprintf(name, sizeof name, "/rig-shm-%ld", i);
		int fd = shm_open(name, O_RDWR | O_CREAT | O_EXCL, 0600);
		if (fd < 0 || ftruncate(fd, (off_t)bytes) != 0) {
			printf("shmloop: segment %ld refused: %s\n", i, strerror(errno));
			return 1;
		}
		char *p = mmap(NULL, bytes, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
		if (p == MAP_FAILED) {
			printf("shmloop: map %ld refused: %s\n", i, strerror(errno));
			return 1;
		}
		for (size_t at = 0; at < bytes; at += 4096)
			p[at] = (char)(i | 1);
		munmap(p, bytes);
		shm_unlink(name);
		close(fd);
	}
	meminfo(&total, &after);
	printf("shmloop: %ld segments of %ld MiB made and dropped, MemAvailable %lld -> %lld KiB\n", n, mib,
	       before, after);
	return after >= 0 && before - after > (long long)mib * 1024 * 4 ? 1 : 0;
}

/* Say which process the hog is, for a row to find in the kill's line. */
static void say_hog(void)
{
	printf("hog: pid %ld\n", (long)getpid());
	fflush(stdout);
}

/* rig shmhog MIB: make /dev/shm segments of MIB MiB, map them shared, write every
 * page and keep each one, mapped and linked, until refused: CEF's way on the N150. */
static int cmd_shmhog(int argc, char **argv)
{
	say_hog();
	long mib = argc > 2 ? atol(argv[2]) : 25;
	size_t bytes = (size_t)mib << 20;
	long long total, available;
	char name[64];
	mkdir("/dev/shm", 01777);
	for (long i = 0;; i++) {
		snprintf(name, sizeof name, "/rig-hog-%ld", i);
		int fd = shm_open(name, O_RDWR | O_CREAT, 0600);
		if (fd < 0 || ftruncate(fd, (off_t)bytes) != 0) {
			printf("shmhog: segment %ld refused: %s\n", i, strerror(errno));
			return 1;
		}
		char *p = mmap(NULL, bytes, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
		if (p == MAP_FAILED) {
			printf("shmhog: map %ld refused: %s\n", i, strerror(errno));
			return 1;
		}
		for (size_t at = 0; at < bytes; at += 4096)
			p[at] = (char)(i | 1);
		/* A second mapper, as a consumer would be: a child maps it too and keeps it. */
		if (argc > 3 && fork() == 0) {
			int cfd = shm_open(name, O_RDWR, 0600);
			char *q = mmap(NULL, bytes, PROT_READ, MAP_SHARED, cfd, 0);
			volatile char c = q == MAP_FAILED ? 0 : q[0];
			(void)c;
			pause();
			_exit(0);
		}
		if (i % 8 == 0) {
			meminfo(&total, &available);
			printf("shmhog: %ld segments held, MemAvailable %lld KiB\n", i + 1, available);
		}
	}
}

/* rig sysvhog MIB: SysV segments of MIB MiB, attached and written, kept (no IPC_RMID). */
static int cmd_sysvhog(int argc, char **argv)
{
	say_hog();
	long mib = argc > 2 ? atol(argv[2]) : 25;
	size_t bytes = (size_t)mib << 20;
	long long total, available;
	for (long i = 0;; i++) {
		int id = shmget(IPC_PRIVATE, bytes, IPC_CREAT | 0600);
		if (id < 0) {
			printf("sysvhog: segment %ld refused: %s\n", i, strerror(errno));
			return 1;
		}
		char *p = shmat(id, NULL, 0);
		if (p == (void *)-1) {
			printf("sysvhog: attach %ld refused: %s\n", i, strerror(errno));
			return 1;
		}
		for (size_t at = 0; at < bytes; at += 4096)
			p[at] = (char)(i | 1);
		if (i % 8 == 0) {
			meminfo(&total, &available);
			printf("sysvhog: %ld segments held, MemAvailable %lld KiB\n", i + 1, available);
		}
	}
}

/* rig anonhog: anonymous memory 16 MiB at a time, every page written, until refused. */
static int cmd_anonhog(void)
{
	say_hog();
	long long total, available;
	for (long i = 0;; i++) {
		char *p = mmap(NULL, 16u << 20, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
		if (p == MAP_FAILED) {
			printf("anonhog: map %ld refused: %s\n", i, strerror(errno));
			return 1;
		}
		for (size_t at = 0; at < (16u << 20); at += 4096)
			p[at] = (char)(i | 1);
		if (i % 8 == 0) {
			meminfo(&total, &available);
			printf("anonhog: %ld MiB held, MemAvailable %lld KiB\n", (i + 1) * 16, available);
		}
	}
}

/* rig mixhog SEGMENTS: SEGMENTS /dev/shm files of 25 MiB, mapped, written and kept,
 * then anonymous memory until the OOM kill: a victim whose files outlive it. */
static int cmd_mixhog(int argc, char **argv)
{
	say_hog();
	long segments = argc > 2 ? atol(argv[2]) : 8;
	size_t bytes = (size_t)25 << 20;
	char name[64];
	mkdir("/dev/shm", 01777);
	for (long i = 0; i < segments; i++) {
		snprintf(name, sizeof name, "/rig-mix-%ld", i);
		int fd = shm_open(name, O_RDWR | O_CREAT, 0600);
		if (fd < 0 || ftruncate(fd, (off_t)bytes) != 0)
			return 1;
		char *p = mmap(NULL, bytes, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
		if (p == MAP_FAILED)
			return 1;
		for (size_t at = 0; at < bytes; at += 4096)
			p[at] = (char)(i | 1);
	}
	printf("mixhog: %ld segments made, now anonymous memory\n", segments);
	fflush(stdout);
	return cmd_anonhog();
}

/* rig shmmap NAME [MS]: map /dev/shm/NAME shared and hold it MS ms, or until killed. */
static int cmd_shmmap(int argc, char **argv)
{
	char path[300];
	long ms = argc > 3 ? atol(argv[3]) : -1;
	if (argc < 3)
		return 2;
	snprintf(path, sizeof path, "/%s", argv[2]);
	int fd = shm_open(path, O_RDWR, 0600);
	struct stat st;
	if (fd < 0 || fstat(fd, &st) != 0) {
		printf("shmmap: %s: %s\n", argv[2], strerror(errno));
		return 1;
	}
	char *p = mmap(NULL, (size_t)st.st_size, PROT_READ, MAP_SHARED, fd, 0);
	if (p == MAP_FAILED) {
		printf("shmmap: %s: %s\n", argv[2], strerror(errno));
		return 1;
	}
	printf("shmmap: %s mapped, %lld bytes\n", argv[2], (long long)st.st_size);
	fflush(stdout);
	if (ms < 0)
		for (;;)
			pause();
	struct timespec pause_for = { ms / 1000, (ms % 1000) * 1000000 };
	nanosleep(&pause_for, NULL);
	return 0;
}

/* rig alive PID|PIDFILE: whether process PID, or the one PIDFILE names, still lives. */
static int cmd_alive(int argc, char **argv)
{
	long pid = argc > 2 ? atol(argv[2]) : 0;
	/* A path: the pid a bystander wrote there. */
	if (argc > 2 && argv[2][0] == '/') {
		FILE *f = fopen(argv[2], "r");
		pid = 0;
		if (!f || fscanf(f, "%ld", &pid) != 1)
			pid = 0;
		if (f)
			fclose(f);
	}
	int lives = pid > 0 && (kill((pid_t)pid, 0) == 0 || errno == EPERM);
	printf("alive: %ld %s\n", pid, lives ? "yes" : "no");
	return lives ? 0 : 1;
}

/* rig shmcount: how many files /dev/shm holds, and MemAvailable. */
static int cmd_shmcount(void)
{
	long long total, available;
	long count = 0;
	DIR *dir = opendir("/dev/shm");
	if (dir) {
		struct dirent *entry;
		while ((entry = readdir(dir)))
			if (entry->d_name[0] != '.')
				count++;
		closedir(dir);
	}
	meminfo(&total, &available);
	printf("shmcount: %ld files in /dev/shm, MemAvailable %lld KiB\n", count, available);
	return 0;
}

static long futex_call(int *word, int op, int value, const struct timespec *timeout)
{
	return syscall(SYS_futex, word, op, value, timeout, NULL, 0);
}

/* rig futex N: a shared futex word in a /dev/shm segment that each process maps
 * itself, at different addresses: the child waits N times (FUTEX_WAIT, not
 * private) for the parent's FUTEX_WAKE; a wait that times out is a wake lost. */
static int cmd_futex(int argc, char **argv)
{
	long n = argc > 2 ? atol(argv[2]) : 100;
	const char *name = "/rig-futex";
	mkdir("/dev/shm", 01777);
	shm_unlink(name);
	int fd = shm_open(name, O_RDWR | O_CREAT, 0600);
	if (fd < 0 || ftruncate(fd, 4096) != 0)
		return 1;
	pid_t pid = fork();
	if (pid == 0) {
		/* A page first, so the child's view lands elsewhere than the parent's. */
		void *shift = mmap(NULL, 3 * 4096, PROT_READ, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
		(void)shift;
		int cfd = shm_open(name, O_RDWR, 0600);
		int *w = mmap(NULL, 4096, PROT_READ | PROT_WRITE, MAP_SHARED, cfd, 0);
		long lost = 0;
		for (long i = 0; i < n; i++) {
			struct timespec two = { 2, 0 };
			while (__atomic_load_n(&w[0], __ATOMIC_ACQUIRE) == (int)(2 * i)) {
				long r = futex_call(&w[0], FUTEX_WAIT, (int)(2 * i), &two);
				if (r != 0 && errno == ETIMEDOUT) {
					lost++;
					break;
				}
			}
			/* Ack: the child's own word, at another offset, woken the same way. */
			__atomic_store_n(&w[16], (int)(i + 1), __ATOMIC_RELEASE);
			futex_call(&w[16], FUTEX_WAKE, 1, NULL);
		}
		printf("futex: child at %p: %ld waits, %ld timed out\n", (void *)w, n, lost);
		_exit(lost ? 1 : 0);
	}
	int *w = mmap(NULL, 4096, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
	long lost = 0;
	for (long i = 0; i < n; i++) {
		struct timespec pause = { 0, 2 * 1000000 };
		nanosleep(&pause, NULL);
		__atomic_store_n(&w[0], (int)(2 * i + 2), __ATOMIC_RELEASE);
		futex_call(&w[0], FUTEX_WAKE, 1, NULL);
		struct timespec two = { 2, 0 };
		while (__atomic_load_n(&w[16], __ATOMIC_ACQUIRE) == (int)i) {
			long r = futex_call(&w[16], FUTEX_WAIT, (int)i, &two);
			if (r != 0 && errno == ETIMEDOUT) {
				lost++;
				break;
			}
		}
	}
	int status = 0;
	waitpid(pid, &status, 0);
	shm_unlink(name);
	printf("futex: parent at %p: %ld wakes, %ld acks timed out; child %s\n", (void *)w, n, lost,
	       WIFEXITED(status) && WEXITSTATUS(status) == 0 ? "ok" : "lost wakes");
	return lost || !WIFEXITED(status) || WEXITSTATUS(status) ? 1 : 0;
}

static int cmd_nap(int argc, char **argv)
{
	long ms = argc > 2 ? atol(argv[2]) : 0;
	/* With a third word, the pid is written there first: a bystander a row checks. */
	if (argc > 3) {
		FILE *f = fopen(argv[3], "w");
		if (f) {
			fprintf(f, "%ld\n", (long)getpid());
			fclose(f);
		}
		printf("nap: pid %ld\n", (long)getpid());
		fflush(stdout);
	}
	struct timespec pause = { ms / 1000, (ms % 1000) * 1000000 };
	if (ms > 0)
		nanosleep(&pause, NULL);
	return 0;
}

static int cmd_spawn(int argc, char **argv)
{
	long count = argc > 2 ? atol(argv[2]) : 0;
	long live_most = argc > 3 ? atol(argv[3]) : 1;
	const char *ms = argc > 4 ? argv[4] : "0";
	/* With a fifth word, the children run `rig threads WORD 0` instead of a nap. */
	const char *threads = argc > 5 ? argv[5] : NULL;
	long started = 0, live = 0, failed_exec = 0, killed = 0;
	long long total, available;
	if (count <= 0 || live_most <= 0)
		return 2;
	while (started < count || live > 0) {
		if (started < count && live < live_most) {
			pid_t pid = fork();
			if (pid < 0) {
				printf("spawn: fork refused at %ld of %ld (%ld live): %s\n", started, count,
				       live, strerror(errno));
				return 1;
			}
			if (pid == 0) {
				char *child[] = { "rig", "nap", (char *)ms, NULL };
				char *crowd[] = { "rig", "threads", (char *)threads, "0", NULL };
				execv("/bin/rig", threads ? crowd : child);
				_exit(127);
			}
			started++;
			live++;
			if (started % 250 == 0) {
				if (meminfo(&total, &available) != 0)
					total = available = -1;
				printf("spawn: %ld started, %ld live, MemAvailable %lld KiB\n", started, live,
				       available);
			}
			continue;
		}
		int status;
		pid_t done = wait(&status);
		if (done < 0) {
			printf("spawn: wait failed with %ld live: %s\n", live, strerror(errno));
			return 1;
		}
		live--;
		if (WIFEXITED(status) && WEXITSTATUS(status) == 127)
			failed_exec++;
		else if (!WIFEXITED(status) || WEXITSTATUS(status) != 0)
			killed++;
		if (failed_exec + killed == 1 && (failed_exec || killed))
			printf("spawn: the first child to fail ended %s %d, %ld started\n",
			       WIFEXITED(status) ? "with" : "by signal",
			       WIFEXITED(status) ? WEXITSTATUS(status) : WTERMSIG(status), started);
	}
	printf("spawn: %ld started, %ld exec refused, %ld ended otherwise\n", started, failed_exec,
	       killed);
	return failed_exec || killed ? 1 : 0;
}

static int cmd_write(int argc, char **argv)
{
	long mib = argc > 3 ? atol(argv[3]) : 1024;
	static char block[1 << 20];
	char path[4096];
	if (argc < 3 || mib <= 0)
		return 2;
	snprintf(path, sizeof path, "%s/rig-write.bin", argv[2]);
	for (size_t i = 0; i < sizeof block; i++)
		block[i] = (char)(i * 131 + 7);
	for (long pass = 1;; pass++) {
		int64_t start = now_ns();
		int fd = open(path, O_WRONLY | O_CREAT | O_TRUNC, 0644);
		if (fd < 0) {
			perror("rig: write");
			return 1;
		}
		for (long i = 0; i < mib; i++) {
			if (write(fd, block, sizeof block) != (ssize_t)sizeof block) {
				perror("rig: write");
				return 1;
			}
		}
		fsync(fd);
		close(fd);
		printf("write: pass %ld, %ld MiB at %.1f MiB/s\n", pass, mib,
		       mib / ((now_ns() - start) / 1e9));
		fflush(stdout);
	}
}

static int cmd_launch(int argc, char **argv)
{
	int fds[2];
	char number[32], line[128];
	long long ctor = 0, swap = 0;
	int64_t t0;
	ssize_t got;
	size_t have = 0;
	pid_t child;
	int status;
	if (argc < 3)
		return 2;
	if (pipe(fds) != 0)
		return 1;
	snprintf(number, sizeof number, "%d", fds[1]);
	setenv("RIG_LAUNCH_FD", number, 1);
	t0 = now_ns();
	snprintf(number, sizeof number, "%lld", (long long)t0);
	setenv("RIG_LAUNCH_T0_NS", number, 1);
	child = fork();
	if (child < 0)
		return 1;
	if (child == 0) {
		close(fds[0]);
		execvp(argv[2], argv + 2);
		perror("rig: launch");
		_exit(127);
	}
	close(fds[1]);
	while (have < sizeof line - 1 &&
	       (got = read(fds[0], line + have, sizeof line - 1 - have)) > 0)
		have += (size_t)got;
	line[have] = 0;
	close(fds[0]);
	if (sscanf(line, "ctor %lld swap %lld", &ctor, &swap) == 2)
		printf("launch: constructor +%.3f ms, first swap returned +%.3f ms\n",
		       (ctor - t0) / 1e6, (swap - t0) / 1e6);
	else
		printf("launch: no first swap reported\n");
	fflush(stdout);
	if (waitpid(child, &status, 0) < 0)
		return 1;
	return WIFEXITED(status) ? WEXITSTATUS(status) : 128 + WTERMSIG(status);
}

static int cmd_fake_game(int argc, char **argv)
{
	const char *fd = getenv("RIG_LAUNCH_FD");
	long ms = argc > 2 ? atol(argv[2]) : 0;
	long long ctor = now_ns(), swap;
	char line[128];
	struct timespec pause = { ms / 1000, (ms % 1000) * 1000000 };
	nanosleep(&pause, NULL);
	swap = now_ns();
	if (fd) {
		int n = snprintf(line, sizeof line, "ctor %lld swap %lld\n", ctor, swap);
		if (write(atoi(fd), line, (size_t)n) != n)
			return 1;
		close(atoi(fd));
	}
	return 0;
}

int main(int argc, char **argv)
{
	const char *c = argc > 1 ? argv[1] : "";
	setvbuf(stdout, NULL, _IOLBF, 0);
	if (!strcmp(c, "cpus"))
		return cmd_cpus();
	if (!strcmp(c, "busy"))
		return cmd_busy(argc, argv);
	if (!strcmp(c, "wake"))
		return cmd_wake(argc, argv);
	if (!strcmp(c, "hold"))
		return cmd_hold(argc, argv);
	if (!strcmp(c, "take"))
		return cmd_take(argc, argv);
	if (!strcmp(c, "spawn"))
		return cmd_spawn(argc, argv);
	if (!strcmp(c, "nap"))
		return cmd_nap(argc, argv);
	if (!strcmp(c, "shmloop"))
		return cmd_shmloop(argc, argv);
	if (!strcmp(c, "futex"))
		return cmd_futex(argc, argv);
	if (!strcmp(c, "shmhog"))
		return cmd_shmhog(argc, argv);
	if (!strcmp(c, "sysvhog"))
		return cmd_sysvhog(argc, argv);
	if (!strcmp(c, "anonhog"))
		return cmd_anonhog();
	if (!strcmp(c, "mixhog"))
		return cmd_mixhog(argc, argv);
	if (!strcmp(c, "shmcount"))
		return cmd_shmcount();
	if (!strcmp(c, "shmmap"))
		return cmd_shmmap(argc, argv);
	if (!strcmp(c, "alive"))
		return cmd_alive(argc, argv);
	if (!strcmp(c, "threads"))
		return cmd_threads(argc, argv);
	if (!strcmp(c, "write"))
		return cmd_write(argc, argv);
	if (!strcmp(c, "launch"))
		return cmd_launch(argc, argv);
	if (!strcmp(c, "fake-game"))
		return cmd_fake_game(argc, argv);
	fprintf(stderr, "usage: rig cpus | busy S | wake [-i US] [-n N] [-d US] | hold [PCT] | "
			"take MIB | spawn N [LIVE] [MS] [THREADS] | nap [MS] [PIDFILE] | threads N [JOIN] | anonhog | "
			"shmhog [MIB] [2] | sysvhog [MIB] | mixhog [N] | shmmap NAME [MS] | shmcount | alive PID|PIDFILE | "
			"shmloop N [MIB] | futex N | write DIR [MIB] | launch PROGRAM ARGS... | fake-game [MS]\n");
	return 2;
}
