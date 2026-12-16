//! Tokio child handles for the freestanding PAL. Command::spawn still
//! returns the actual std process backend error if no launcher is present.
use super::{SpawnedChild,Kill};
use crate::io::{AsyncRead,AsyncWrite,ReadBuf,blocking::Blocking};
use std::{io,process,pin::Pin,task::{Context,Poll},time::Duration,future::Future};
#[derive(Debug)]
pub(crate) struct Child(process::Child,Option<Pin<Box<crate::time::Sleep>>>);
impl Child{
    pub(crate) fn id(&self)->u32{self.0.id()}
    pub(crate) fn try_wait(&mut self)->io::Result<Option<process::ExitStatus>>{self.0.try_wait()}
}
impl Kill for Child{fn kill(&mut self)->io::Result<()>{self.0.kill()}}
impl Future for Child{
    type Output=io::Result<process::ExitStatus>;
    fn poll(mut self:Pin<&mut Self>,cx:&mut Context<'_>)->Poll<Self::Output>{
        loop{
            if let Some(s)=self.try_wait()?{return Poll::Ready(Ok(s))}
            let timer=self.1.get_or_insert_with(||Box::pin(crate::time::sleep(Duration::from_millis(10))));
            if timer.as_mut().poll(cx).is_pending(){return Poll::Pending}
            self.1=None;
        }
    }
}
#[derive(Debug)]
pub(crate) struct Pipe<T>(Blocking<T>);
pub(crate) type ChildStdin=Pipe<process::ChildStdin>;
pub(crate) type ChildStdout=Pipe<process::ChildStdout>;
pub(crate) type ChildStderr=Pipe<process::ChildStderr>;
pub(crate) fn stdio<T>(stream:T)->io::Result<Pipe<T>> where T:sealed::ChildPipe {
    // SAFETY: Only std child stdio types can implement ChildPipe.
    // stdout/stderr implement OS pipe reads and stdin is write-only.
    Ok(Pipe(unsafe{Blocking::new(stream)}))
}
mod sealed{
    pub trait ChildPipe{}
    impl ChildPipe for std::process::ChildStdin{}
    impl ChildPipe for std::process::ChildStdout{}
    impl ChildPipe for std::process::ChildStderr{}
}
impl<T:Into<process::Stdio>> Pipe<T>{
    pub fn into_stdio(self)->io::Result<process::Stdio>{
        self.0.ferrix_take().map(Into::into).ok_or(io::ErrorKind::WouldBlock.into())
    }
}
impl<T:io::Read+Unpin+Send+'static> AsyncRead for Pipe<T>{
    fn poll_read(mut self:Pin<&mut Self>,cx:&mut Context<'_>,buf:&mut ReadBuf<'_>)->Poll<io::Result<()>>{
        Pin::new(&mut self.0).poll_read(cx,buf)
    }
}
impl AsyncWrite for ChildStdin{
    fn poll_write(mut self:Pin<&mut Self>,cx:&mut Context<'_>,buf:&[u8])->Poll<io::Result<usize>>{
        Pin::new(&mut self.0).poll_write(cx,buf)
    }
    fn poll_flush(mut self:Pin<&mut Self>,cx:&mut Context<'_>)->Poll<io::Result<()>>{Pin::new(&mut self.0).poll_flush(cx)}
    fn poll_shutdown(mut self:Pin<&mut Self>,cx:&mut Context<'_>)->Poll<io::Result<()>>{Pin::new(&mut self.0).poll_shutdown(cx)}
}
pub(crate) fn build_child(mut c:process::Child)->io::Result<SpawnedChild>{
    Ok(SpawnedChild{
        stdin:c.stdin.take().map(stdio).transpose()?,
        stdout:c.stdout.take().map(stdio).transpose()?,
        stderr:c.stderr.take().map(stdio).transpose()?,
        child:Child(c,None)
    })
}
