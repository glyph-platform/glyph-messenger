# Durable application delivery (#3)

`glyph.redb` and `mls/mls.redb` are independent redb databases. There is no
transaction spanning these files. Delivery uses a durable recovery journal
instead of claiming cross-file atomicity.

## Receive and recover

1. Verify the signed transport envelope. MLS retries reach the application even
   when their transport nonce was seen before; other payloads retain the nonce
   filter. MLS author authentication still happens before journal commit.
2. Accept only the next cloud sequence (`applied + 1`). A gap or failure leaves
   later sequences unapplied. Polling requests from the committed cursor.
3. In **one transaction in mls.redb**, persist the updated MLS provider values,
   group membership, recoverable plaintext (or Welcome/handshake result), and
   ciphertext replay identity. A failed operation restores the live provider
   and group from the last committed snapshot.
4. Apply the journal result to glyph.redb. For a Chat payload, message data,
   message-ID index, preview/unread changes, sequence-to-message marker and
   applied cursor commit in **one transaction in glyph.redb**. ID conflicts
   fail; duplicates preserve the existing timestamp, record and unread count.
   Receipt status and removal of that recipient's outbox entries also commit
   together. Their subsequent cursor update is independently retryable.
5. Emit Delivered/Read and UI message events only after the message transaction
   succeeds. Clear the cloud journal after application succeeds; keep a durable
   completion marker for direct ciphertext. A duplicate Chat retries its receipt
   without inserting the message, incrementing unread, fetching attachments or
   emitting another incoming-message event.

Startup and periodic retry replay unfinished journals before new cloud batches.
If the process stops after MLS commit but before message commit, recovery uses
the plaintext journal; it never attempts to consume the MLS generation again.
If it stops after message commit, recovery observes the committed cursor and
retries the receipt. Welcome recovery recreates the chat and group subscription.
Ciphertext replay records also handle server retries assigning a second sequence
to the same ciphertext after an acceptance response is lost.

## Send and acknowledge

The local outgoing MessageRecord commits before sealing. Sealing an application
message commits the sending ratchet and retry ciphertext together in mls.redb.
The sender also retains evidence for recognising its own cloud log entries;
an arbitrary envelope claiming the local sender cannot advance the cursor.

For direct delivery, copy signed retry bytes into glyph.redb outbox before
submitting to the transport. Clear the MLS outgoing journal only after that
durable handoff. A crash during the handoff may copy bytes twice, which is safe
for the idempotent receiver. Transport queue acceptance never deletes outbox.
An authenticated recipient's Delivered, Ack or Read removes only that peer's
correlated entries, atomically with the stored receipt status.

For cloud delivery, retain the MLS outgoing journal until ServerEnvelopeAck.
That response transfers retry responsibility to the server's committed log;
it is server acceptance, not recipient delivery. The outgoing message remains
Sent until a recipient receipt arrives. Lost acceptance responses can cause
duplicate server log entries, handled by the receiver's ciphertext journal.

## Tests and limits

Tests inject table-write and pre-commit errors on isolated stores, close and
reopen both databases, repeat ciphertext and sequence delivery, fail receipt
transport, and supply a sequence gap or invalid decoded payload. No test
corrupts a user's database. Crypto tests additionally fail MLS Welcome,
decrypt, outgoing-seal and journal-cleanup commits.

The contract covers application Chat persistence and its delivery receipts.
It does not make transient call/media effects transactional or promise durable
attachment blob downloads. A persistently invalid sequence deliberately blocks
progress rather than silently skipping data.

Replay identities, direct completion records and sent-envelope evidence are
currently retained without garbage collection. They include recoverable
plaintext and grow with traffic; local storage protection and retention policies
must account for these tables. Old uncorrelated outbox control messages have no
recipient receipt contract and are conservatively retained. Existing database
state created by older clients cannot retroactively acquire journal evidence;
an old own-sender cloud envelope without such evidence blocks safely.
