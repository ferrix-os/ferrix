// Freestanding support for the pinned SQLite amalgamation in the Ferrix PAL.
// No OS files, extension loading or host system calls. Use :memory: only.
#include <stddef.h>
#include <stdint.h>
#include <stdatomic.h>
#include <string.h>
#include <stdlib.h>
#include "sqlite3.h"
extern void *fx_alloc(size_t,size_t);
extern void fx_free(void *,size_t,size_t);
extern void fx_random(void *,size_t);
extern uint64_t fx_clock(size_t);
extern size_t fx_slot(void);
extern void fx_yield(void);
extern void fx_sleep(uint64_t);

void *malloc(size_t n) {
    if (n > PTRDIFF_MAX-16) return NULL;
    unsigned char *p=fx_alloc(n+16,16);
    if (!p) return NULL;
    *(size_t *)p=n;
    return p+16;
}
void free(void *p) {
    if (p) {
        unsigned char *b=(unsigned char *)p-16;
        fx_free(b,*(size_t *)b+16,16);
    }
}
void *realloc(void *p,size_t n) {
    if (!n) { free(p); return NULL; }
    void *q=malloc(n);
    if (q && p) {
        size_t old=*(size_t *)((unsigned char *)p-16);
        memcpy(q,p,n<old?n:old);
        free(p);
    }
    return q;
}
int strncmp(const char *a,const char *b,size_t n) {
    for (;n;--n,++a,++b)
        if (!*a || *a!=*b) return (unsigned char)*a-(unsigned char)*b;
    return 0;
}
int strcmp(const char *a,const char *b) {
    while (*a && *a==*b) { ++a; ++b; }
    return (unsigned char)*a-(unsigned char)*b;
}
char *strchr(const char *s,int c) {
    do { if (*s==(char)c) return (char *)s; } while (*s++);
    return NULL;
}
char *strrchr(const char *s,int c) {
    char *r=NULL;
    do { if (*s==(char)c) r=(char *)s; } while (*s++);
    return r;
}
size_t strspn(const char *s,const char *set) {
    size_t i=0;
    while (s[i] && strchr(set,s[i])) ++i;
    return i;
}
size_t strcspn(const char *s,const char *set) {
    size_t i=0;
    while (s[i] && !strchr(set,s[i])) ++i;
    return i;
}
void *memchr(const void *p,int c,size_t n) {
    const unsigned char *b=p;
    for (size_t i=0;i<n;++i) if (b[i]==(unsigned char)c) return (void *)(b+i);
    return NULL;
}
typedef int (*Compare)(const void *,const void *);
static void swap(unsigned char *a,unsigned char *b,size_t size) {
    while (size--) { unsigned char v=*a; *a++=*b; *b++=v; }
}
static void sift(unsigned char *p,size_t i,size_t n,size_t size,Compare cmp) {
    while (i<n/2) {
        size_t j=2*i+1;
        if (j+1<n && cmp(p+j*size,p+(j+1)*size)<0) ++j;
        if (cmp(p+i*size,p+j*size)>=0) break;
        swap(p+i*size,p+j*size,size);
        i=j;
    }
}
void qsort(void *base,size_t n,size_t size,Compare cmp) {
    unsigned char *p=base;
    for (size_t i=n/2;i;) sift(p,--i,n,size,cmp);
    while (n>1) { --n; swap(p,p+n*size,size); sift(p,0,n,size,cmp); }
}

// Slot zero belongs to the bootstrap thread. Every PAL worker owns a
// distinct slot for its entire lifetime. Encode unlocked as zero.
struct sqlite3_mutex { atomic_size_t owner; unsigned depth; };
static sqlite3_mutex shared[16];
static int ok(void) { return SQLITE_OK; }
static sqlite3_mutex *make_mutex(int kind) {
    if (kind>=2) return kind<16 ? &shared[kind] : NULL;
    sqlite3_mutex *m=malloc(sizeof(*m));
    if (m) { atomic_init(&m->owner,0); m->depth=0; }
    return m;
}
static void release_mutex(sqlite3_mutex *m) { free(m); }
static int attempt(sqlite3_mutex *m) {
    size_t id=fx_slot()+1,zero=0;
    if (atomic_load(&m->owner)!=id &&
        !atomic_compare_exchange_strong(&m->owner,&zero,id)) return SQLITE_BUSY;
    ++m->depth;
    return SQLITE_OK;
}
static void enter(sqlite3_mutex *m) { while (attempt(m)!=SQLITE_OK) fx_yield(); }
static void leave(sqlite3_mutex *m) {
    if (atomic_load(&m->owner)!=fx_slot()+1 || !m->depth) __builtin_trap();
    if (!--m->depth) atomic_store(&m->owner,0);
}
int fx_sqlite_setup(void) {
    static sqlite3_mutex_methods methods={
        ok,ok,make_mutex,release_mutex,enter,attempt,leave,NULL,NULL
    };
    return sqlite3_config(SQLITE_CONFIG_MUTEX,&methods);
}
static int random_bytes(sqlite3_vfs *v,int n,char *out) {
    if (n<=0) return 0;
    fx_random(out,(size_t)n);
    return n;
}
static int delay(sqlite3_vfs *v,int us) {
    if (us<=0) return 0;
    fx_sleep((uint64_t)us*1000);
    return us;
}
static int now(sqlite3_vfs *v,sqlite3_int64 *out) {
    *out=210866760000000LL+fx_clock(1)*1000;
    return SQLITE_OK;
}
static int julian(sqlite3_vfs *v,double *out) {
    sqlite3_int64 t;
    now(v,&t);
    *out=t/86400000.0;
    return SQLITE_OK;
}
static int unavailable(sqlite3_vfs *v,const char *name,sqlite3_file *f,int flags,int *out) {
    f->pMethods=NULL;
    return SQLITE_CANTOPEN;
}
static int no_delete(sqlite3_vfs *v,const char *name,int sync) {return SQLITE_IOERR_DELETE;}
static int absent(sqlite3_vfs *v,const char *name,int flags,int *out) {*out=0;return SQLITE_OK;}
static int no_path(sqlite3_vfs *v,const char *s,int n,char *out) {return SQLITE_CANTOPEN;}
static sqlite3_vfs vfs={
    .iVersion=2,.szOsFile=sizeof(sqlite3_file),.mxPathname=512,.zName="ferrix",
    .xOpen=unavailable,.xDelete=no_delete,.xAccess=absent,.xFullPathname=no_path,
    .xRandomness=random_bytes,.xSleep=delay,.xCurrentTime=julian,.xCurrentTimeInt64=now
};
int sqlite3_os_init(void) { return sqlite3_vfs_register(&vfs,1); }
int sqlite3_os_end(void) { return sqlite3_vfs_unregister(&vfs); }
