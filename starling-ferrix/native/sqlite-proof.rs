unsafe extern "C" { fn fx_sqlite_setup() -> i32; }

fn exercise_db() {
    // Must run before any SQLite function or worker thread starts.
    assert_eq!(unsafe { fx_sqlite_setup() }, 0);
    sqlx::any::install_default_drivers();
    let rt = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
    rt.block_on(async {
        let pool = sqlx::any::AnyPoolOptions::new().max_connections(1)
            .connect("sqlite::memory:").await.unwrap();
        for ddl in include!("schema.rs") {
            sqlx::query(ddl).execute(&pool).await.unwrap();
        }
        let seconds = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_secs();
        let db_seconds:i64=sqlx::query_scalar("SELECT unixepoch('now')").fetch_one(&pool).await.unwrap();
        assert!(seconds>1700000000 && seconds.abs_diff(db_seconds as u64)<=2);
        let fraction:f64=sqlx::query_scalar("SELECT 5.0/2.0").fetch_one(&pool).await.unwrap();
        assert_eq!(fraction,2.5);
        let add="INSERT INTO account(server_id,id,name,email,created_at_ms,last_active_ms) VALUES(1,?,?,'',0,0)";
        let mut tx=pool.begin().await.unwrap();
        sqlx::query(add).bind(1i64).bind("native").execute(&mut *tx).await.unwrap();
        sqlx::query("INSERT INTO channel_acl VALUES(1,0,?)").bind(vec![1u8,0,255]).execute(&mut *tx).await.unwrap();
        tx.commit().await.unwrap();
        let dup=sqlx::query(add).bind(2i64).bind("native").execute(&pool).await.unwrap_err();
        assert!(dup.as_database_error().unwrap().is_unique_violation());
        let mut tx=pool.begin().await.unwrap();
        sqlx::query("INSERT INTO ban VALUES(1,1,x'7f000001',32,'native',NULL,'test',0,30)").execute(&mut *tx).await.unwrap();
        tx.rollback().await.unwrap();
        let rows:i64=sqlx::query_scalar("SELECT count(*) FROM ban").fetch_one(&pool).await.unwrap();
        assert_eq!(rows,0);
        let acl:Vec<u8>=sqlx::query_scalar("SELECT acls FROM channel_acl WHERE server_id=1").fetch_one(&pool).await.unwrap();
        assert_eq!(acl,[1,0,255]);
        let integrity:String=sqlx::query_scalar("PRAGMA integrity_check").fetch_one(&pool).await.unwrap();
        assert_eq!(integrity,"ok");
        pool.close().await;
    });
}
