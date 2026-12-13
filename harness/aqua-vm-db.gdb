# Observe Big Sur 20G1443 registration and the first atomic replacement.
set pagination off
handle SIG32 SIG33 SIG34 SIG35 SIG36 SIG37 SIG38 SIG39 SIG40 nostop noprint pass
set debuginfod enabled off
python
import gdb
import hashlib
pid = gdb.selected_inferior().pid
maps = open('/proc/%d/maps' % pid).readlines()
kernel = next(line for line in maps if 'r-xp' in line and
              'prefix-apple-db/usr/lib/system/libsystem_kernel.dylib' in line)
base = int(kernel.split('-')[0], 16)
with open(kernel.split()[-1], 'rb') as f:
    digest = hashlib.sha256(f.read()).hexdigest()
if digest != '6c815cd0e19f65127c384c8ab89664eaa0f6081200765cca9fde37474426cf24':
    raise gdb.GdbError('Unexpected libsystem_kernel, recheck _cerror_nocancel offset')
if not any(line.startswith('7fff20000000-') and 'dyld_shared_cache_x86_64' in line for line in maps):
    raise gdb.GdbError('Expected the Big Sur cache at 0x7fff20000000')


class Trace(gdb.Breakpoint):
    def stop(self):
        print(' '.join(r+'='+hex(int(gdb.parse_and_eval('$'+r))) for r in ('rip','rax','rbx','r12','r13','rcx')))
        # Enable errno tracing only across NSFileManager replacement.
        if self.location == '*0x7fff229d3c3a':
            err.enabled = True
        if self == err:
            print(gdb.execute('bt 10', to_string=True))
        return False
err = Trace('*%#x' % (base+0x20680))
err.condition = '$edi == 78'
err.enabled = False
# FSNode bundle return, dictionary construction and registration status.
for off in [0x94c7ee, 0x94cd15, 0x94c92c, 0x94d395, 0x94d406,
            0x94c5ed, 0x94a253, 0x859918, 0x29d3c3a]:
    Trace('*%#x' % (0x7fff20000000+off))
end
break *0x7fff229d3c40
continue
detach
quit
