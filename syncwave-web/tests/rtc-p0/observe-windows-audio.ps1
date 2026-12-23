param([Parameter(Mandatory)][string]$RootPids)

$ErrorActionPreference = 'Stop'
$roots = @($RootPids.Split(',') | ForEach-Object { [uint32]::Parse($_) })
if ($roots.Count -ne 2 -or $roots[0] -eq $roots[1]) { throw 'Expected two distinct Electron fixture processes' }
$processes = @(Get-CimInstance -ClassName Win32_Process -Property ProcessId, ParentProcessId)
$groups = [System.Collections.Generic.List[uint32[]]]::new()
foreach ($root in $roots) {
    if (!($processes | Where-Object ProcessId -eq $root)) { throw 'An Electron fixture process is unavailable' }
    $members = [System.Collections.Generic.HashSet[uint32]]::new()
    $null = $members.Add($root)
    do {
        $found = $false
        foreach ($process in $processes) {
            if ($members.Contains([uint32]$process.ParentProcessId) -and $members.Add([uint32]$process.ProcessId)) {
                $found = $true
            }
        }
    } while ($found)
    $groups.Add([uint32[]]@($members))
}

Add-Type -TypeDefinition @'
using System;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Threading;

[ComImport, Guid("A95664D2-9614-4F35-A746-DE8DB63617E6"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IRtcDeviceEnumerator {
    [PreserveSig] int EnumAudioEndpoints(int direction, int mask, out IntPtr values);
    [PreserveSig] int GetDefaultAudioEndpoint(int direction, int role, out IRtcAudioDevice device);
}

[ComImport, Guid("D666063F-1587-4E43-81F1-B948E807363F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IRtcAudioDevice {
    [PreserveSig] int Activate(ref Guid id, uint context, IntPtr activation, [MarshalAs(UnmanagedType.IUnknown)] out object result);
}

[ComImport, Guid("77AA99A0-1BD6-484F-8BC7-2C654C9A9B6F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IRtcSessionManager {
    [PreserveSig] int GetAudioSessionControl(IntPtr guid, uint flags, out IntPtr control);
    [PreserveSig] int GetSimpleAudioVolume(IntPtr guid, uint flags, out IntPtr volume);
    [PreserveSig] int GetSessionEnumerator(out IRtcSessionEnumerator enumerator);
}

[ComImport, Guid("E2F5BB11-0570-40CA-ACDD-3AA01277DEE8"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IRtcSessionEnumerator {
    [PreserveSig] int GetCount(out int count);
    [PreserveSig] int GetSession(int index, out IRtcSessionControl control);
}

[ComImport, Guid("BFB7FF88-7239-4FC9-8FA2-07C950BE9C6D"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IRtcSessionControl {
    [PreserveSig] int GetState(out int value);
    [PreserveSig] int GetDisplayName(out IntPtr name);
    [PreserveSig] int SetDisplayName(IntPtr name, IntPtr context);
    [PreserveSig] int GetIconPath(out IntPtr path);
    [PreserveSig] int SetIconPath(IntPtr path, IntPtr context);
    [PreserveSig] int GetGroupingParam(out Guid group);
    [PreserveSig] int SetGroupingParam(ref Guid group, IntPtr context);
    [PreserveSig] int RegisterAudioSessionNotification(IntPtr events);
    [PreserveSig] int UnregisterAudioSessionNotification(IntPtr events);
    [PreserveSig] int GetSessionIdentifier(out IntPtr identifier);
    [PreserveSig] int GetSessionInstanceIdentifier(out IntPtr identifier);
    [PreserveSig] int GetProcessId(out uint process);
}

[ComImport, Guid("C02216F6-8C67-4B5B-9D00-D008E73E0064"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IRtcMeter {
    [PreserveSig] int GetPeakValue(out float peak);
}

public static class RtcWindowsOutput {
    public sealed class Result {
        public float Peak;
        public int Reads;
    }

    public static Result[] Observe(uint[][] groups) {
        var type = Type.GetTypeFromCLSID(new Guid("BCDE0395-E52F-467C-8E3D-C4579291692E"));
        var devices = (IRtcDeviceEnumerator)Activator.CreateInstance(type);
        IRtcAudioDevice device = null;
        object activated = null;
        var output = new Result[groups.Length];
        for (int i = 0; i < output.Length; i++) output[i] = new Result();
        try {
            Marshal.ThrowExceptionForHR(devices.GetDefaultAudioEndpoint(0, 1, out device));
            var managerId = typeof(IRtcSessionManager).GUID;
            Marshal.ThrowExceptionForHR(device.Activate(ref managerId, 23, IntPtr.Zero, out activated));
            var manager = (IRtcSessionManager)activated;
            var elapsed = Stopwatch.StartNew();
            while (elapsed.ElapsedMilliseconds < 1000) {
                Marshal.ThrowExceptionForHR(manager.GetSessionEnumerator(out var sessions));
                try {
                    Marshal.ThrowExceptionForHR(sessions.GetCount(out int count));
                    for (int i = 0; i < count; i++) {
                        Marshal.ThrowExceptionForHR(sessions.GetSession(i, out var session));
                        try {
                            // Multi-process sessions cannot be attributed to this fixture.
                            if (session.GetProcessId(out uint process) != 0) continue;
                            for (int group = 0; group < groups.Length; group++) {
                                if (Array.IndexOf(groups[group], process) < 0) continue;
                                if (session is IRtcMeter meter && meter.GetPeakValue(out float peak) == 0) {
                                    output[group].Peak = Math.Max(output[group].Peak, peak);
                                    output[group].Reads++;
                                }
                            }
                        } finally { Marshal.ReleaseComObject(session); }
                    }
                } finally { Marshal.ReleaseComObject(sessions); }
                Thread.Sleep(30);
            }
            return output;
        } finally {
            if (activated != null) Marshal.ReleaseComObject(activated);
            if (device != null) Marshal.ReleaseComObject(device);
            Marshal.ReleaseComObject(devices);
        }
    }
}
'@

[RtcWindowsOutput]::Observe($groups.ToArray()) |
    Select-Object Peak, Reads | ConvertTo-Json -Compress
