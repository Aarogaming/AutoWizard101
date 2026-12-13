<#
.SYNOPSIS
Reports the current bordered layout and client pixel size from a Maelstrom windows report.
.EXAMPLE
pwsh -File tools/read_w101_window_layout.ps1 -Inventory .local/windows.json -Report .local/layout.json
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string]$Inventory,
    [Parameter(Mandatory)] [string]$Report
)

$ErrorActionPreference = 'Stop'
$inventoryData = Get-Content -LiteralPath $Inventory -Raw | ConvertFrom-Json
if ($inventoryData.schemaVersion -ne 1 -or $inventoryData.command -ne 'windows') {
    throw 'Use a Maelstrom windows report with schema version 1.'
}
$matchingWindows = @($inventoryData.windows | Where-Object {
    $_.processName -eq 'WizardGraphicalClient' -and $_.title -eq 'Wizard101'
})
if ($matchingWindows.Count -ne 1) {
    throw 'The inventory does not identify exactly one Wizard101 game window.'
}
$target = $matchingWindows[0]
$windowHandle = [IntPtr]([long]$target.handle)

Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Text;

public static class WizardWindowReadOnlyProbe {
    [StructLayout(LayoutKind.Sequential)]
    public struct Rect { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern bool IsZoomed(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr hwnd, out Rect rect);
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll", EntryPoint="GetWindowLongW")]
    public static extern uint ReadStyle(IntPtr hwnd, int index);
    [DllImport("user32.dll")]
    public static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)]
    public static extern int GetWindowText(IntPtr hwnd, StringBuilder title, int capacity);
}
'@

function Test-SameWindow {
    [uint32]$ownerProcessId = 0
    $threadId = [WizardWindowReadOnlyProbe]::GetWindowThreadProcessId(
        $windowHandle, [ref]$ownerProcessId)
    if ($threadId -eq 0 -or $ownerProcessId -ne $target.processId) { return $false }
    $title = [System.Text.StringBuilder]::new(128)
    if ([WizardWindowReadOnlyProbe]::GetWindowText($windowHandle, $title, $title.Capacity) -eq 0 -or
        $title.ToString() -ne 'Wizard101') { return $false }
    $client = Get-Process -Id $ownerProcessId -ErrorAction SilentlyContinue
    return $null -ne $client -and
        $client.ProcessName -eq 'WizardGraphicalClient' -and
        $client.StartTime.ToUniversalTime().Ticks.ToString() -eq $target.startedUtcTicksText
}

if (!(Test-SameWindow)) { throw 'The window changed after inventory.' }
$foregroundBefore = [WizardWindowReadOnlyProbe]::GetForegroundWindow()
$style = [WizardWindowReadOnlyProbe]::ReadStyle($windowHandle, -16)
$minimized = [WizardWindowReadOnlyProbe]::IsIconic($windowHandle)
$maximized = [WizardWindowReadOnlyProbe]::IsZoomed($windowHandle)
$clientRect = [WizardWindowReadOnlyProbe+Rect]::new()
$originalDpiContext = [WizardWindowReadOnlyProbe]::SetThreadDpiAwarenessContext([IntPtr](-4))
if ($originalDpiContext -eq [IntPtr]::Zero) { throw 'The placement probe could not set its DPI context.' }
try {
    $windowDpi = [WizardWindowReadOnlyProbe]::GetDpiForWindow($windowHandle)
    if ($style -eq 0 -or $windowDpi -eq 0 -or ![WizardWindowReadOnlyProbe]::GetClientRect($windowHandle, [ref]$clientRect)) {
        throw 'The exact game window did not return complete placement metadata.'
    }
} finally {
    [void][WizardWindowReadOnlyProbe]::SetThreadDpiAwarenessContext($originalDpiContext)
}
if (!(Test-SameWindow)) { throw 'The game window changed during the placement read.' }
$foregroundAfter = [WizardWindowReadOnlyProbe]::GetForegroundWindow()
$foreground = if ($foregroundBefore -ne [IntPtr]::Zero -and $foregroundBefore -eq $foregroundAfter) {
    $foregroundAfter -eq $windowHandle
} else { $null }

$read = [ordered]@{
    schemaVersion = 1
    command = 'wizard101-window-layout'
    observedAt = (Get-Date).ToString('o')
    handle = $target.handle
    processId = $target.processId
    startedUtcTicksText = $target.startedUtcTicksText
    windowCaption = ($style -band 0x00C00000) -eq 0x00C00000
    sizingBorder = ($style -band 0x00040000) -ne 0
    popupStyle = ($style -band [uint32]2147483648) -ne 0
    minimized = $minimized
    maximized = $maximized
    foreground = $foreground
    dpi = $windowDpi
    clientWidth = $clientRect.Right - $clientRect.Left
    clientHeight = $clientRect.Bottom - $clientRect.Top
}
$json = $read | ConvertTo-Json
$stream = [System.IO.File]::Open($Report, [System.IO.FileMode]::CreateNew)
try {
    $bytes = [System.Text.Encoding]::UTF8.GetBytes($json)
    $stream.Write($bytes, 0, $bytes.Length)
} finally {
    $stream.Dispose()
}
$json
