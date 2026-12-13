# Record the effective token of the actual launched process, without paths or usernames.
Add-Type -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;
using System.Security.Principal;

public static class StackRinseQualificationToken {
    [DllImport("kernel32.dll", SetLastError=true)] static extern IntPtr OpenProcess(uint access, bool inherit, int pid);
    [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr handle);
    [DllImport("advapi32.dll", SetLastError=true)] static extern bool OpenProcessToken(IntPtr process, uint access, out IntPtr token);
    [DllImport("advapi32.dll", SetLastError=true)] static extern bool GetTokenInformation(IntPtr token, int kind, IntPtr info, uint length, out uint needed);
    [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr window);
    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();

    public static bool Focus(IntPtr window) {
        if (GetForegroundWindow() != window) SetForegroundWindow(window);
        return window != IntPtr.Zero && GetForegroundWindow() == window;
    }

    public static object Inspect(int pid) {
        IntPtr process = OpenProcess(0x1000, false, pid);
        if (process == IntPtr.Zero) throw new Win32Exception();
        IntPtr token = IntPtr.Zero;
        IntPtr buffer = IntPtr.Zero;
        try {
            // WindowsPrincipal uses an impersonation-token copy for the effective-role check.
            if (!OpenProcessToken(process, 0x000A, out token)) throw new Win32Exception();
            uint needed;
            GetTokenInformation(token, 25, IntPtr.Zero, 0, out needed);
            if (needed < IntPtr.Size || needed > 4096) throw new InvalidOperationException("Unexpected integrity token size.");
            buffer = Marshal.AllocHGlobal((int)needed);
            if (!GetTokenInformation(token, 25, buffer, needed, out needed)) throw new Win32Exception();
            string integrity = new SecurityIdentifier(Marshal.ReadIntPtr(buffer)).Value;
            if (!GetTokenInformation(token, 20, buffer, 4, out needed)) throw new Win32Exception();
            bool elevated = Marshal.ReadInt32(buffer) != 0;
            using (var identity = new WindowsIdentity(token)) {
                return new { integrity, elevated, administratorEnabled =
                    new WindowsPrincipal(identity).IsInRole(WindowsBuiltInRole.Administrator) };
            }
        } finally {
            if (buffer != IntPtr.Zero) Marshal.FreeHGlobal(buffer);
            if (token != IntPtr.Zero) CloseHandle(token);
            CloseHandle(process);
        }
    }
}
'@
