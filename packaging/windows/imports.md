# Windows imports and the declared minimum

The package policy is x64 Windows 10 version 1507 (build 10240) or later, with
its Universal C Runtime. **To be tried on a clean real Windows installation**;
this is an import-based floor, not a claim that the minimum system has passed.

Read PE imports, not the Rust target's name or the linker command. The packager
writes `objdump -p` for both staged executables to target/windows-package/imports.txt.
Keep that report with each release's evidence and recheck when the toolchain,
dependencies or link profile changes. Dynamically loaded graphics, window and
accessibility functions may add requirements that the static imports cannot show.
Inspected on 28 December 2026 in a trial package at commit 715ecf0d, with its icon and details linked in: the window's program imports from
29 DLLs, the command line's from 13. Neither imports a vcruntime or msvcp DLL.

| Direct import | Consequence |
|---|---|
| UCRT api-ms-win-crt-* DLLs | Needs the Universal C Runtime, included in Windows 10; these are GNU/LLVM builds, so do not prescribe a VC++ redistributable merely because they are Rust executables |
| kernel32 GetSystemTimePreciseAsFileTime | Windows 8 or later |
| api-ms-win-core-synch-l1-2-0 WaitOnAddress | Windows 8 or later |
| bcryptprimitives ProcessPrng | Windows 8 or later |

The static imports reach Windows 8 APIs, with UCRT as an additional prerequisite.
Windows 10 build 10240 is the first Windows with UCRT included, so it is the declared
minimum without adding a separate runtime installer. A debug build of the window
imports GetDpiForWindow and its kin (Windows 10 1607), which the packaged programs
do not: read the package, not another build.

Microsoft documents [UCRT deployment](https://learn.microsoft.com/en-us/cpp/windows/universal-crt-deployment),
[WaitOnAddress](https://learn.microsoft.com/en-us/windows/win32/api/synchapi/nf-synchapi-waitonaddress),
and [ProcessPrng](https://learn.microsoft.com/en-us/windows/win32/seccng/processprng).
[VersionNT remains 603 on Windows 10](https://learn.microsoft.com/en-us/troubleshoot/windows-client/application-management/versionnt-value-for-windows-10-server),
so the MSI's launch condition checks the native registry's CurrentBuildNumber
and x64 presence instead. Maintenance/uninstallation remains possible even
when the prerequisite is no longer met.

Under Wine, on 28 December 2026: a trial's installer went over one of version
0.1.0 and removed what that had put there, an equal and an older one were refused
with nothing changed, one was refused where the registry said Windows 8.1, and
removal left no file. Wine is not Windows: [releasing](../../docs/releasing.md)
says what is to be tried there.
