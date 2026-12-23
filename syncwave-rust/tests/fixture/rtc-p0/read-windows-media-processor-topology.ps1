param([Parameter(Mandatory)][string]$OutputPath)

$ErrorActionPreference = 'Stop'
if (!$IsWindows) { throw 'CPU-set evidence uses the native Windows API' }

Add-Type -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;

public static class SyncwaveMediaProcessorProbe
{
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool GetSystemCpuSetInformation(IntPtr information, uint length, out uint written, IntPtr process, uint flags);

    [DllImport("kernel32.dll")]
    static extern IntPtr GetCurrentProcess();

    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool GetProcessAffinityMask(IntPtr process, out UIntPtr processMask, out UIntPtr systemMask);

    public static byte[] CpuSets()
    {
        uint size;
        GetSystemCpuSetInformation(IntPtr.Zero, 0, out size, GetCurrentProcess(), 0);
        if (size == 0 || size > 16 * 1024 * 1024) throw new Win32Exception(Marshal.GetLastWin32Error());
        var block = Marshal.AllocHGlobal(checked((int)size));
        try {
            uint length;
            if (!GetSystemCpuSetInformation(block, size, out length, GetCurrentProcess(), 0) || length > size)
                throw new Win32Exception(Marshal.GetLastWin32Error());
            var result = new byte[length];
            Marshal.Copy(block, result, 0, result.Length);
            return result;
        } finally { Marshal.FreeHGlobal(block); }
    }

    public static ulong[] AffinityMasks()
    {
        UIntPtr process, system;
        if (!GetProcessAffinityMask(GetCurrentProcess(), out process, out system))
            throw new Win32Exception(Marshal.GetLastWin32Error());
        return new ulong[] { process.ToUInt64(), system.ToUInt64() };
    }
}
'@

$bytes = [SyncwaveMediaProcessorProbe]::CpuSets()
$sets = @(for ($offset = 0; $offset -lt $bytes.Length;) {
  if ($bytes.Length - $offset -lt 8) { throw 'Incomplete CPU-set record header' }
  $size = [BitConverter]::ToUInt32($bytes, $offset)
  $type = [BitConverter]::ToUInt32($bytes, $offset + 4)
  if ($size -lt 8 -or $size -gt $bytes.Length - $offset) { throw 'Invalid CPU-set record length' }
  if ($type -eq 0) {
    if ($size -lt 20) { throw 'Incomplete CPU-set record' }
    [ordered]@{
      group = [BitConverter]::ToUInt16($bytes, $offset + 12);
      logicalProcessor = $bytes[$offset + 14]; core = $bytes[$offset + 15];
      lastLevelCache = $bytes[$offset + 16]; numaNode = $bytes[$offset + 17];
      efficiencyClass = $bytes[$offset + 18]; parked = ($bytes[$offset + 19] -band 1) -ne 0;
    }
  }
  $offset += $size
})
if (!$sets.Count) { throw 'No logical processors identified' }
$affinity = [SyncwaveMediaProcessorProbe]::AffinityMasks()
[ordered]@{
  utc = [DateTimeOffset]::UtcNow.ToString('o'); processMask = '{0:X}' -f $affinity[0]; systemMask = '{0:X}' -f $affinity[1];
  processors = $sets;
} | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $OutputPath -Encoding utf8
