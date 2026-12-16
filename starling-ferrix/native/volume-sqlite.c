// Single-process, multi-connection SQLite VFS over the isolated volume.
// The first 96 sectors are file headers. Use fixed disjoint data extents
// so damaged directory bytes can never redirect one file into another.
extern int fx_sector(uint8_t op,uint32_t sector,unsigned char *page);
enum { FILES=96, SECTORS=10920, CAP=SECTORS*512, REGIONS=16, PATHMAX=190 };
_Static_assert(FILES*(SECTORS+1)<=1048568,"partition bounds");
typedef struct {
    char name[PATHMAX+1];
    uint32_t length, refs, readers, shm_refs;
    void *writer, *pending, *exclusive;
    void *region[REGIONS];
    int locks[SQLITE_SHM_NLOCK];
} Node;
typedef struct {
    sqlite3_file base;
    Node *node;
    int level, readonly, mapped;
    int locks[SQLITE_SHM_NLOCK];
} File;
static Node nodes[FILES];
static sqlite3_mutex io_lock;
static int mounted;
static uint32_t checksum(const unsigned char *p) {
    uint32_t c=~0u;
    for (int i=0;i<508;i++) {
        c^=p[i];
        for (int b=0;b<8;b++) c=(c>>1)^(0xedb88320u & (0u-(c&1)));
    }
    return ~c;
}
static int save(Node *n) {
    unsigned char b[512]={0};
    if (*n->name) {
        memcpy(b,"FXSQL001",8);
        memcpy(b+8,&n->length,4);
        memcpy(b+12,n->name,sizeof(n->name));
        uint32_t crc=checksum(b);
        memcpy(b+508,&crc,4);
    }
    if (fx_sector(2,n-nodes,b)) { mounted=-1; return SQLITE_IOERR_WRITE; }
    return SQLITE_OK;
}
static int mount_files(void) {
    if (mounted) return mounted>0 ? SQLITE_OK : SQLITE_IOERR;
    mounted=-1;
    for (int i=0;i<FILES;i++) {
        unsigned char b[512];
        if (fx_sector(1,i,b)) return SQLITE_IOERR_READ;
        int j=0;
        while (j<512 && !b[j]) ++j;
        if (j==512) continue;
        uint32_t stored;
        memcpy(&stored,b+508,4);
        if (memcmp(b,"FXSQL001",8) || stored!=checksum(b) || !b[12] || b[12+PATHMAX]) return SQLITE_CORRUPT;
        Node *n=nodes+i;
        memcpy(&n->length,b+8,4);
        memcpy(n->name,b+12,sizeof(n->name));
        if (n->length>CAP) return SQLITE_CORRUPT;
        for (int k=0;k<i;k++) if (!strcmp(nodes[k].name,n->name)) return SQLITE_CORRUPT;
    }
    mounted=1;
    return SQLITE_OK;
}
static Node *lookup(const char *name) {
    for (int i=0;i<FILES;i++) if (!strcmp(nodes[i].name,name)) return nodes+i;
    return NULL;
}
static int sync_volume(void) {
    return fx_sector(3,0,NULL) ? SQLITE_IOERR_FSYNC : SQLITE_OK;
}
static int copy_bytes(Node *n,uint32_t off,unsigned char *buf,int count,int writing) {
    while (count>0) {
        uint32_t sector=FILES+(n-nodes)*SECTORS+off/512;
        unsigned char b[512];
        int start=off%512;
        int size=count<512-start ? count : 512-start;
        if ((!writing || size!=512) && fx_sector(1,sector,b)) return SQLITE_IOERR_READ;
        if (writing) {
            if (buf) memcpy(b+start,buf,size);
            else memset(b+start,0,size);
            if (fx_sector(2,sector,b)) return SQLITE_IOERR_WRITE;
        } else memcpy(buf,b+start,size);
        if (buf) buf+=size;
        off+=size;
        count-=size;
    }
    return SQLITE_OK;
}
static int disk_read(sqlite3_file *p,void *buf,int count,sqlite3_int64 off) {
    Node *n=((File*)p)->node;
    if (off<0 || count<0) return SQLITE_IOERR_READ;
    enter(&io_lock);
    int avail=off<n->length ? n->length-off : 0;
    int rc=copy_bytes(n,off,buf,count<avail?count:avail,0);
    if (!rc && count>avail) {
        memset((unsigned char*)buf+avail,0,count-avail);
        rc=SQLITE_IOERR_SHORT_READ;
    }
    leave(&io_lock);
    return rc;
}
static int disk_write(sqlite3_file *p,const void *buf,int count,sqlite3_int64 off) {
    File *f=(File*)p;
    if (f->readonly) return SQLITE_READONLY;
    if (off<0 || count<0 || off>CAP-count) return SQLITE_FULL;
    Node *n=f->node;
    enter(&io_lock);
    int rc=SQLITE_OK;
    if (off>n->length) rc=copy_bytes(n,n->length,NULL,off-n->length,1);
    if (!rc) rc=copy_bytes(n,off,(unsigned char*)buf,count,1);
    if (!rc && off+count>n->length) {
        n->length=off+count;
        rc=save(n);
    }
    leave(&io_lock);
    return rc;
}
static int disk_truncate(sqlite3_file *p,sqlite3_int64 length) {
    File *f=(File*)p;
    if (f->readonly) return SQLITE_READONLY;
    if (length<0 || length>CAP) return SQLITE_FULL;
    Node *n=f->node;
    enter(&io_lock);
    int rc=SQLITE_OK;
    if (length>n->length) rc=copy_bytes(n,n->length,NULL,length-n->length,1);
    if (!rc) {n->length=length; rc=save(n);}
    leave(&io_lock);
    return rc;
}
static int disk_sync(sqlite3_file *p,int flags) {
    enter(&io_lock);
    int rc=sync_volume();
    leave(&io_lock);
    return rc;
}
static int disk_size(sqlite3_file *p,sqlite3_int64 *size) {
    enter(&io_lock);
    *size=((File*)p)->node->length;
    leave(&io_lock);
    return SQLITE_OK;
}
static int disk_lock(sqlite3_file *p,int level) {
    File *f=(File*)p;
    Node *n=f->node;
    int rc=SQLITE_OK;
    enter(&io_lock);
    if (level>f->level) {
        if (level==SQLITE_LOCK_SHARED) {
            if (n->pending || n->exclusive) rc=SQLITE_BUSY;
            else ++n->readers;
        } else if (f->level<SQLITE_LOCK_SHARED || (n->writer && n->writer!=f)) rc=SQLITE_BUSY;
        else {
            n->writer=f;
            if (level>=SQLITE_LOCK_PENDING) n->pending=f;
            if (level==SQLITE_LOCK_EXCLUSIVE) {
                if (n->readers>1) {f->level=SQLITE_LOCK_PENDING;rc=SQLITE_BUSY;}
                else n->exclusive=f;
            }
        }
        if (!rc) f->level=level;
    }
    leave(&io_lock);
    return rc;
}
static int disk_unlock(sqlite3_file *p,int level) {
    File *f=(File*)p;
    Node *n=f->node;
    enter(&io_lock);
    if (level<f->level) {
        if (n->exclusive==f) n->exclusive=NULL;
        if (n->pending==f) n->pending=NULL;
        if (n->writer==f) n->writer=NULL;
        if (level==SQLITE_LOCK_NONE) --n->readers;
        f->level=level;
    }
    leave(&io_lock);
    return SQLITE_OK;
}
static int reserved(sqlite3_file *p,int *out) {
    enter(&io_lock);
    *out=((File*)p)->node->writer!=NULL;
    leave(&io_lock);
    return SQLITE_OK;
}
static int shm_map(sqlite3_file *p,int index,int size,int extend,void volatile **out) {
    File *f=(File*)p;
    Node *n=f->node;
    *out=NULL;
    if (index<0 || index>=REGIONS || size!=32768) return SQLITE_IOERR_SHMMAP;
    enter(&io_lock);
    if (!f->mapped) {f->mapped=1;++n->shm_refs;}
    void **region=&n->region[index];
    if (!*region && extend) {
        *region=malloc(size);
        if (*region) memset(*region,0,size);
    }
    *out=*region;
    int rc=extend && !*region ? SQLITE_NOMEM : SQLITE_OK;
    leave(&io_lock);
    return rc;
}
static int shm_lock(sqlite3_file *p,int start,int count,int flags) {
    File *f=(File*)p;
    Node *n=f->node;
    if (start<0 || count<=0 || count>SQLITE_SHM_NLOCK-start) return SQLITE_IOERR_SHMLOCK;
    enter(&io_lock);
    int rc=SQLITE_OK;
    int lock=flags&SQLITE_SHM_LOCK;
    int shared_lock=flags&SQLITE_SHM_SHARED;
    if (lock) for (int i=start;i<start+count;i++) {
        if (f->locks[i] || (shared_lock?n->locks[i]<0:n->locks[i]!=0)) {
            rc=SQLITE_BUSY;
            break;
        }
    }
    if (!rc) for (int i=start;i<start+count;i++) {
        int value=lock?(shared_lock?1:-1):0;
        n->locks[i]+=value-f->locks[i];
        f->locks[i]=value;
    }
    leave(&io_lock);
    return rc;
}
static void barrier(sqlite3_file *p) {atomic_thread_fence(memory_order_seq_cst);}
static int shm_unmap(sqlite3_file *p,int del) {
    File *f=(File*)p;
    Node *n=f->node;
    enter(&io_lock);
    if (f->mapped) {
        f->mapped=0;
        for (int i=0;i<SQLITE_SHM_NLOCK;i++) {
            n->locks[i]-=f->locks[i];
            f->locks[i]=0;
        }
        if (!--n->shm_refs) for (int j=0;j<REGIONS;j++) {
            free(n->region[j]); n->region[j]=NULL;
        }
    }
    leave(&io_lock);
    return SQLITE_OK;
}
static int disk_close(sqlite3_file *p) {
    shm_unmap(p,0);
    disk_unlock(p,SQLITE_LOCK_NONE);
    enter(&io_lock);
    --((File*)p)->node->refs;
    p->pMethods=NULL;
    leave(&io_lock);
    return SQLITE_OK;
}
static int control(sqlite3_file *p,int op,void *arg) {return SQLITE_NOTFOUND;}
static int sector_size(sqlite3_file *p) {return 512;}
static int characteristics(sqlite3_file *p) {return 0;}
static const sqlite3_io_methods methods={
    2,disk_close,disk_read,disk_write,disk_truncate,disk_sync,disk_size,
    disk_lock,disk_unlock,reserved,control,sector_size,characteristics,
    shm_map,shm_lock,barrier,shm_unmap,NULL,NULL
};
static int path(sqlite3_vfs *v,const char *s,int size,char *out) {
    if (!s || !*s) return SQLITE_CANTOPEN;
    size_t len=strlen(s);
    if (len>PATHMAX || len>=(size_t)size) return SQLITE_CANTOPEN;
    memcpy(out,s,len+1);
    return SQLITE_OK;
}
static int disk_open(sqlite3_vfs *v,const char *name,sqlite3_file *p,int flags,int *out) {
    File *f=(File*)p;
    memset(f,0,sizeof(*f));
    if (!name || !*name || strlen(name)>PATHMAX || (flags&SQLITE_OPEN_DELETEONCLOSE)) return SQLITE_CANTOPEN;
    enter(&io_lock);
    int rc=mount_files();
    Node *n=lookup(name);
    if (!rc && n && (flags&SQLITE_OPEN_EXCLUSIVE)) rc=SQLITE_CANTOPEN;
    if (!rc && !n) {
        if (!(flags&SQLITE_OPEN_CREATE)) rc=SQLITE_CANTOPEN;
        else if (!(n=lookup(""))) rc=SQLITE_FULL;
        else {
            memcpy(n->name,name,strlen(name)+1);
            rc=save(n);
        }
    }
    if (!rc) {
        f->node=n;
        ++n->refs;
        f->readonly=!!(flags&SQLITE_OPEN_READONLY);
        p->pMethods=&methods;
        if (out) *out=flags;
    }
    leave(&io_lock);
    return rc;
}
static int disk_delete(sqlite3_vfs *v,const char *name,int sync) {
    if (!name || !*name) return SQLITE_IOERR_DELETE;
    enter(&io_lock);
    int rc=mount_files();
    Node *n=lookup(name);
    if (!rc) {
        if (!n) rc=SQLITE_IOERR_DELETE_NOENT;
        else if (n->refs) rc=SQLITE_IOERR_DELETE;
        else {
            memset(n,0,sizeof(*n));
            rc=save(n);
            if (!rc && sync) rc=sync_volume();
        }
    }
    leave(&io_lock);
    return rc;
}
static int disk_access(sqlite3_vfs *v,const char *name,int flags,int *out) {
    enter(&io_lock);
    int rc=mount_files();
    *out=name && *name && lookup(name)!=NULL;
    leave(&io_lock);
    return rc;
}
static sqlite3_vfs vfs={
    .iVersion=2,.szOsFile=sizeof(File),.mxPathname=PATHMAX,.zName="ferrix",
    .xOpen=disk_open,.xDelete=disk_delete,.xAccess=disk_access,.xFullPathname=path,
    .xRandomness=random_bytes,.xSleep=delay,.xCurrentTime=julian,.xCurrentTimeInt64=now
};
int sqlite3_os_init(void) { return sqlite3_vfs_register(&vfs,1); }
int sqlite3_os_end(void) { return sqlite3_vfs_unregister(&vfs); }
