# When the machine-wide kill is made: the progress test

*2026-12-31. F-109 (ledger 8613, filed at 12880). What was measured, the mend made with
it, and what is proposed after.*

A kill is the answer to a machine with no room left. It is wrong while clean
file cache could make the room. Three places ask for it, each after a progress
test of its own.

| Who asks | Its test today | Programs may take what its reclaim gave |
|---|---|---|
| A reservation's growth (`mm::reservation_grow`) | since 3cdf9eb88: no kill in 128 rounds while a reclaim gives all it was asked for | yes |
| A program's fault (`oom::machine_out_of_memory`) | 16 reclaims that gave some, or one that gave nothing | yes |
| The kernel's heap (`mm::heap_or_kill`) | 8 reclaims that gave some, or one that gave nothing, and free frames under the watermark | no |

## What is known

**The kill F-109 was reserved for was most likely the growth's.** The N150's event log of
2026-11-11, 01:31, says: pid 5519 (Endfield) killed for the kernel's heap,
"8193 frames free, the watermark 8192", with about 5.7 GB of cache.
`heap_or_kill` returns before it asks when the free count is at the watermark
or over it. The box ran images of 10 and 11 November that hold
`reservation_grow` (e4950d169, 2026-11-09). Of the kills for the heap in
`logs/`, every one under the watermark is of 8 or 9 November and has 0 to 336
frames free, with one program holding the machine; every later one is over it.
So the growth most likely asked, and 3cdf9eb88 answers it. The line alone does
not show it: 8193 is one frame over, where the least of 66 recorded lines over
the watermark has 37, and the count is tested before the line is printed, so one
frame freed between would give the same line. What makes the growth much the
likelier: with some 8,190 frames free the heap is refused only a large run, or
beside a promise of about that size, and one page would have been served. BR.1's
record of the rounds at that kill was never had, and the box has not run the
mend.

**The heap's own reclaims cannot be taken by programs.** A program's frame is
refused at the watermark and the outstanding promise (`Floor::Program`), the
kernel's at the promise alone (`Floor::Kernel`). A round asks for the request, at
least 32 pages, and what the free count lacks of the programs' floor besides (of the
watermark alone until 2027-01-01), so one that gives all it was asked for leaves
the heap a watermark's worth beyond the promise, which no program may take.
A heap kill with cache left needs reclaims that give little while there is much.
One way is known by reading: a writable btrfs file has one reclaim at a time
(`Still::reclaiming`), and a second task's reclaim of the same file takes
nothing from it. With the cache in one file, a reclaim can so find nothing
beside another that is under way.

**A fault asked for too little.** Measured on 2026-12-31 (`f109t-stress`, ten
boots, and `f109t-press`, four; 7d64f01d3, not for landing): a fault's eighth
and ninth reclaim is met in ordinary runs, with 90,000 to 158,000 pages of cache
left (354 to 620 MiB). Every reclaim gave the 32 pages it was asked for. From one
round to the next the free count rose by just those in 64 of 86 steps, 1619, 1651,
1683, and the fault was still refused; in 21 it did not rise.
A program's frame is refused at the watermark **and the outstanding promise**
(`mm::program_floor`), and `oom::machine_want` counted what the free count lacked
of the watermark alone. So beside a btrfs write's promise each reclaim gave a
fill's worth, and a fault more than 16 x 32 = 512 frames under the floor ends in
the machine-wide kill beside a full cache. That takes a
watermark over 512 frames, a machine of more than about 256 MiB: a growth is
admitted only over the floor, only the kernel's own frames take the count under it
afterwards, and they stop at the promise, so at most a watermark is missing, 976
frames on the stress row's machine and 8,192 on 16 GiB. The most seen was about
288, and no kill from it. The page cache's own reclaim had the same fault and was given the floor by
`L.mm.82`; these two callers were left: `machine_want`, and `reclaim_for`, a
refused pin's, which answers a driver `ENOMEM` rather than kill.

**Faults do lose frames to others.** In those 21 steps of 86 something took what the
reclaim gave. It held a fault up by a round or two and was not what kept it
refused.

## Linux

Read in 6.18.54, `mm/page_alloc.c`, `should_reclaim_retry`, called from
`__alloc_pages_slowpath`:

* A reclaim that made progress sets the count of failures back to nothing. The
  kill comes after more than `MAX_RECLAIM_RETRIES` (16) rounds **in a row**
  that made none.
* Before each retry it asks whether the request would fit if every reclaimable
  page were reclaimed. If not, it goes to the kill at once.
* `__alloc_pages_may_oom` tries once more before it kills, for a kill made
  beside it.

So Linux never kills because others took what a reclaim gave, and one reclaim
that finds nothing is not yet a reason. Ferrix's fault test differs in both.

## Done with this note

`machine_want` and `reclaim_for` ask for what the free count lacks of
`program_floor`. One reclaim then leaves the retry a frame, unless another task
took it. The check: 1,024 frames promised, the free count held 512 under the
floor, one reclaim for each caller. No line is added to ring 0.

## Built on 2027-01-01 for what was proposed below (F-109 closed)

* **Gave all:** the heap goes on for 128 rounds, as the growth did, and for a second at
  the most. A fault keeps its 16: it asks for a frame, and one that gave all leaves it one.
* **Gave part:** as before, 8 rounds, 16 for a fault. And so for the heap where all was
  given and the request is refused with frames enough free: it wants a run, which no
  reclaim makes, and 128 rounds would give away 512 MiB of cache for it.
* **Gave nothing:** while another task's reclaim is under way, a millisecond's wait and
  again, within the same rounds; otherwise the kill. That holds for the heap, a growth, a
  fault, and a page of the cache, whose reader or writer was answered `ENOMEM` or `ENOSPC`.
  Where none is under way each tries once more first: another's may have ended between
  this task's reclaim and its look, its frames back (ledger 12914 P1).
  Another's reclaim is any other's, not only one of the same file: a wait for nothing
  costs at most the rounds, in milliseconds.

Not built: a line that says how much cache was left at a kill.

## Proposed, as it stood

One progress test for all three callers, given what the last reclaim did:

1. **Gave all it was asked for:** there is cache left. Try again, no kill,
   for at most 128 rounds (the growth's bound today).
2. **Gave part:** try again, at most as often as today (8 or 16 rounds).
3. **Gave nothing:** if another task's reclaim is under way, wait for a moment
   and try again, at most as often as in 2; if none is, kill.

Before a kill, the request is tried once more. A kill made with cache left says
so in its line, with the rounds and the cache's size (BR.1's record, for the
next time).

This is for a fault that loses its frames to others sixteen times, and for a file
with a reclaim under way. Neither was seen: the most lost in a row was two. It
costs ring 0 lines that need a rise, so it waits for a trace that shows one of them
with the change above in, and needs a bound in time beside the one in rounds. 

**Beside it (ledger 12880, H4).** `note_headroom` compared the free count with half
the watermark, while the kernel's frames are refused at the promise, so beside a
promise of half a watermark or more the headroom was never refilled. It was met in use: in 3 of ten
boots of test-btrfs-stress the kernel stood under the half, at the least with 344 of
its 976 frames beside a promise of 496, and the 840 free in all kept the flag down
(head0-stress). Nothing failed. It counts what is free beyond the promise since
2027-01-01 (L.mm.137). `heap_or_kill` returned
at the watermark too: beside such a promise, with no cache left, the heap was refused
without a kill. Since 2027-01-01 it asks under the promise and the watermark together.

**Whom the kill chooses (2027-01-01; F-163 (a)).** The most resident pages alone
chose badly beside a promise: the frames of a process inside its job's reservation go
back to that promise when it ends, where nobody outside may take them, and the next
look ended the next server. `oom::gives` counts what the asker may have: every resident
page of a process outside any reservation, or, for a fault, inside the asker's own; of
another, those past all that is drawn from its reservation. The kernel's heap has no own:
it is tried again at the promise, as nobody's. That count includes what its kernel objects
drew, and every process of the job's, so it errs towards passing over. With nobody to
choose the refusal stands, as before. Under `fast` no server holds a promise, and they
are chosen by size as they were.

Not proposed: a
floor for programs above the kernel's (the heap has one), a background reclaim
(KS), a choice of victim that spares drivers by name.
