mod ids;
mod storage;
use storage::{Store, Migration};
include!("migrations.rs");

async fn open_store(service:&str,migrations:&[Migration<'_>],limit:u32)->Store {
    let store=Store::open(&format!("sqlite:/data/{service}.db?mode=rwc"),limit).await.unwrap();
    store.migrate(migrations).await.unwrap();
    store.migrate(migrations).await.unwrap();
    let applied:i64=sqlx::query_scalar("SELECT COUNT(*) FROM starling_migration WHERE applied_at_ms>1700000000000").fetch_one(store.pool()).await.unwrap();
    assert_eq!(applied as usize,migrations.len());
    let keys:i64=sqlx::query_scalar("PRAGMA foreign_keys").fetch_one(store.pool()).await.unwrap();
    assert_eq!(keys,1);
    let mode:String=sqlx::query_scalar("PRAGMA journal_mode").fetch_one(store.pool()).await.unwrap();
    assert_eq!(mode,"wal");
    store
}

unsafe extern "C" { fn fx_sqlite_setup() -> i32; }
fn exercise_db(link:&ferrix_rt::native::channel::Channel<ferrix_rt::Kernel>) {
    let report=|step| {link.write(&[7,step,0,0,0]).unwrap();};
    assert_eq!(unsafe { fx_sqlite_setup() }, 0);
    let rt=tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
    rt.block_on(async {
        report(80);
        let users=open_store("userdata",USERDATA,2).await;
        report(81);
        let perms=open_store("permissions",PERMISSIONS,1).await;
        let bans=open_store("moderation",MODERATION,1).await;
        report(82);
        let pool=users.pool();
        let mut writer=pool.acquire().await.unwrap();
        sqlx::query("PRAGMA wal_autocheckpoint=0").execute(&mut *writer).await.unwrap();
        let count="SELECT count(*) FROM account";
        let exists:i64=sqlx::query_scalar(count).fetch_one(&mut *writer).await.unwrap();
        if exists==0 {
            report(83);
            let mut reader=pool.acquire().await.unwrap();
            sqlx::query("BEGIN").execute(&mut *reader).await.unwrap();
            let before:i64=sqlx::query_scalar(count).fetch_one(&mut *reader).await.unwrap();
            assert_eq!(before,0);
            sqlx::query("BEGIN IMMEDIATE").execute(&mut *writer).await.unwrap();
            let add="INSERT INTO account(server_id,id,name,email,created_at_ms,last_active_ms) VALUES(1,?,'native','',0,0)";
            sqlx::query(add).bind(1i64).execute(&mut *writer).await.unwrap();
            sqlx::query("COMMIT").execute(&mut *writer).await.unwrap();
            let old:i64=sqlx::query_scalar(count).fetch_one(&mut *reader).await.unwrap();
            assert_eq!(old,0);
            sqlx::query("COMMIT").execute(&mut *reader).await.unwrap();
            let new:i64=sqlx::query_scalar(count).fetch_one(&mut *reader).await.unwrap();
            assert_eq!(new,1);
            let duplicate=sqlx::query(add).bind(2i64).execute(&mut *writer).await.unwrap_err();
            assert!(duplicate.as_database_error().unwrap().is_unique_violation());
            sqlx::query("INSERT INTO channel_acl VALUES(1,0,?)").bind(vec![1u8,0,255]).execute(perms.pool()).await.unwrap();
            report(84);
            let mut tx=bans.pool().begin().await.unwrap();
            sqlx::query("INSERT INTO ban VALUES(1,1,x'7f000001',32,'native',NULL,'test',0,30)").execute(&mut *tx).await.unwrap();
            tx.rollback().await.unwrap();
            report(85);
            loop {thread::sleep(Duration::from_secs(1));}
        }
        let name:String=sqlx::query_scalar("SELECT name FROM account WHERE server_id=1 AND id=1").fetch_one(&mut *writer).await.unwrap();
        assert_eq!(name,"native");
        let acl:Vec<u8>=sqlx::query_scalar("SELECT acls FROM channel_acl WHERE server_id=1").fetch_one(perms.pool()).await.unwrap();
        assert_eq!(acl,[1,0,255]);
        let rows:i64=sqlx::query_scalar("SELECT count(*) FROM ban").fetch_one(bans.pool()).await.unwrap();
        assert_eq!(rows,0);
        drop(writer);
        for store in [users,perms,bans] {
            let integrity:String=sqlx::query_scalar("PRAGMA integrity_check").fetch_one(store.pool()).await.unwrap();
            assert_eq!(integrity,"ok");
            let result:(i64,i64,i64)=sqlx::query_as("PRAGMA wal_checkpoint(TRUNCATE)").fetch_one(store.pool()).await.unwrap();
            assert_eq!(result,(0,0,0));
            store.pool().close().await;
        }
        report(86);
    });
}
