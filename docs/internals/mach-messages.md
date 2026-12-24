# Mach messages

Applies to Big Sur `20G1443`. **[host]** marks what was seen only on the Mac we develop on (macOS 27.2.1, `26B131`, native and under Rosetta).

## `mach_msg_destroy` does not unmap every region

A received out-of-line region belongs to the receiver, but `mach_msg_destroy` leaves some of them mapped:

- **Ordinary regions:** it unmaps one only if the descriptor's `deallocate` byte is set **[mac]**. In a received message that byte does not say who owns the memory. It is clear for a region sent with `MACH_MSG_PHYSICAL_COPY` and set for one sent with `MACH_MSG_VIRTUAL_COPY`, also when the sender had set it in both.
- **A send that times out:** the kernel puts the message back into the sender's buffer the same way, so the byte the sender had set is clear afterwards for a physical copy **[host]**.
- **Volatile regions** (descriptor type 3): it skips them, whatever the byte says **[binary]**, **[host]**.
- **Arrays of ports:** it releases the rights, and the memory if the byte is set **[binary]**. The byte was set for either copy option **[host]**.

`Buffer::destroy` in [`message.rs`](../../crates/sys/src/mach/message.rs) therefore sets the byte, and turns a volatile descriptor into an ordinary one, before it calls `mach_msg_destroy`.

## Tags of received regions

Received regions have user tag 0 on Big Sur **[mac]**. On macOS 27 a region of 4096 bytes or less has tag 0, and one of 100,000 bytes or more and every array of ports has tag 20 (`VM_MEMORY_MACH_MSG`) **[host]**, so a leak check that counts only untagged memory misses them.
