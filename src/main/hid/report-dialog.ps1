# Sends HID reports one after another on one handle and prints the input reports fetched after each, one hex
# line each. For devices that answer through HidD_GetInputReport (which node-hid doesn't expose) and need more
# than one question. Usage: report-dialog.ps1 <path> <size> <input report id> <step>[,<step>...]
#   step   <hex report>:<w = WriteFile, s = HidD_SetOutputReport>:<pause before reading, ms>:<reads>:<ms between reads>
# With -Until, it stops as soon as the text of the answers matches that pattern.
param([string]$Path, [int]$Size, [int]$InputReportId, [string]$Steps, [string]$Until = '')
$ErrorActionPreference = 'Stop'
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;
public static class HidDialog {
  [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
  public static extern SafeFileHandle CreateFile(string name, uint access, uint share, IntPtr security, uint disposition, uint flags, IntPtr template);
  [DllImport("kernel32.dll", SetLastError = true)]
  public static extern bool WriteFile(SafeFileHandle h, byte[] buffer, uint count, out uint written, IntPtr overlapped);
  [DllImport("hid.dll", SetLastError = true)]
  public static extern bool HidD_SetOutputReport(SafeFileHandle h, byte[] buffer, int length);
  [DllImport("hid.dll", SetLastError = true)]
  public static extern bool HidD_GetInputReport(SafeFileHandle h, byte[] buffer, int length);
}
'@
function Read-Report {
  $report = New-Object byte[] ($Size)
  $report[0] = [byte]$InputReportId
  if ([HidDialog]::HidD_GetInputReport($handle, $report, $Size) -and $report[1] -gt 0) { return ,$report }
  return $null
}
$handle = [HidDialog]::CreateFile($Path, 0xC0000000L, 3, [IntPtr]::Zero, 3, 0, [IntPtr]::Zero)
if ($handle.IsInvalid) { exit 2 }
$sent = 0
try {
  for ($i = 0; $i -lt 5; $i++) { [void](Read-Report) } # answers to somebody else's question
  $text = ''
  :all foreach ($step in $Steps.Split(',')) {
    $hex, $how, $pause, $reads, $gap = $step.Split(':')
    $request = New-Object byte[] ($Size)
    for ($i = 0; $i -lt $hex.Length / 2 -and $i -lt $Size; $i++) { $request[$i] = [Convert]::ToByte($hex.Substring($i * 2, 2), 16) }
    $written = [uint32]0
    if ($how -eq 's') { $ok = [HidDialog]::HidD_SetOutputReport($handle, $request, $Size) }
    else { $ok = [HidDialog]::WriteFile($handle, $request, [uint32]$Size, [ref]$written, [IntPtr]::Zero) }
    if (-not $ok) { continue }
    $sent++
    Start-Sleep -Milliseconds ([int]$pause)
    for ($i = 0; $i -lt [int]$reads; $i++) {
      Start-Sleep -Milliseconds ([int]$gap)
      $report = Read-Report
      if ($null -eq $report) { continue }
      [Console]::Out.WriteLine(($report | ForEach-Object { $_.ToString('x2') }) -join '')
      $length = [Math]::Min([int]$report[1], $Size - 3)
      $text += [Text.Encoding]::ASCII.GetString($report, 3, $length)
      if ($Until -and $text -match $Until) { break all }
    }
  }
} finally {
  $handle.Dispose()
}
if ($sent -eq 0) { exit 3 }
