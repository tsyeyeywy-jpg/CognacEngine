param([Parameter(Mandatory=$true)][int]$LauncherId)
$ErrorActionPreference = 'Stop'
$root = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..\..'))
$source = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '@PAYLOAD@'))
$backup = Join-Path $PSScriptRoot 'rollback'
$log = Join-Path $root 'tmp\update.log'
$committed = [Collections.Generic.List[string]]::new()
$added = [Collections.Generic.List[string]]::new()
$launcher = Join-Path $root 'congac-launcher.exe'
# An antivirus looks at new programs for some seconds, and nobody can move them meanwhile.
function Invoke-Patiently([scriptblock]$Step) {
    for ($turn = 1; ; $turn++) {
        try {& $Step; return} catch {if ($turn -ge 20) {throw}; Start-Sleep -Milliseconds 500}
    }
}
# Another copy of Congac elsewhere is not in the way. (Windows does not say where a program with higher rights was started from.)
function Get-Ours {
    Get-Process -Name 'congac','congac-native','congac-pack','congac-native-make' -ErrorAction SilentlyContinue |
        Where-Object {!$_.Path -or $_.Path.StartsWith("$($root.TrimEnd('\'))\", [StringComparison]::OrdinalIgnoreCase)}
}
try {
    if (!(Test-Path -LiteralPath $launcher -PathType Leaf)) {throw 'Unexpected installation folder'}
    if (!$source.StartsWith("$PSScriptRoot\", [StringComparison]::OrdinalIgnoreCase)) {throw 'Unexpected archive path'}
    $parent = Get-Process -Id $LauncherId -ErrorAction SilentlyContinue
    if ($parent -and !$parent.WaitForExit(30000)) {throw 'Close the launcher and try again.'}
    # (What the launcher had started ends with it.)
    $until = (Get-Date).AddSeconds(15)
    while (Get-Ours) {
        if ((Get-Date) -ge $until) {throw 'Close the game before installing an update.'}
        Start-Sleep -Milliseconds 500
    }
    $paths = @('congac.exe','native\congac_native.dll','native\congac-native-make.exe','native\congac-pack.exe','bin\congac_controls.dll')
    if (Test-Path -LiteralPath (Join-Path $source 'congac.ico') -PathType Leaf) {$paths += 'congac.ico'}
    $paths += 'congac-launcher.exe'
    foreach ($path in $paths) {
        $from = Join-Path $source $path
        $to = Join-Path $root $path
        $old = Join-Path $backup $path
        if (!(Test-Path -LiteralPath $from -PathType Leaf)) {throw "Missing $path"}
        if (Test-Path -LiteralPath $to -PathType Leaf) {
            [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($old))
            Invoke-Patiently {[IO.File]::Replace($from,$to,$old)}
            $committed.Add($path)
        } else {
            # (Deleted here, or new in this version.)
            [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($to))
            Invoke-Patiently {[IO.File]::Move($from,$to)}
            $added.Add($path)
        }
    }
    "Updated $($committed.Count + $added.Count) program files. Rollback files at $backup" | Set-Content -LiteralPath $log -Encoding UTF8
} catch {
    $reason = $_.Exception.Message
    for ($i=$committed.Count-1;$i -ge 0;$i--) {
        $path=$committed[$i]
        try {
            [IO.File]::Replace((Join-Path $backup $path),(Join-Path $root $path),(Join-Path $source $path))
        } catch {
            $reason += " $path could not be put back from $backup."
        }
    }
    foreach ($path in $added) {Remove-Item -LiteralPath (Join-Path $root $path) -Force -ErrorAction SilentlyContinue}
    "Update not installed. $reason" | Set-Content -LiteralPath $log -Encoding UTF8
}
if (Test-Path -LiteralPath $launcher -PathType Leaf) {
    Start-Process -FilePath $launcher -WorkingDirectory $root
}
