param([Parameter(Mandatory=$true)][int]$LauncherId)
$ErrorActionPreference = 'Stop'
$root = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..\..'))
$source = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '@PAYLOAD@'))
$backup = Join-Path $PSScriptRoot 'rollback'
$log = Join-Path $root 'tmp\update.log'
$committed = [Collections.Generic.List[string]]::new()
$launcher = Join-Path $root 'congac-launcher.exe'
try {
    if (!(Test-Path -LiteralPath $launcher -PathType Leaf)) {throw 'Unexpected installation folder'}
    if (!$source.StartsWith("$PSScriptRoot\", [StringComparison]::OrdinalIgnoreCase)) {throw 'Unexpected archive path'}
    $parent = Get-Process -Id $LauncherId -ErrorAction SilentlyContinue
    if ($parent -and !$parent.WaitForExit(30000)) {throw 'Close the launcher and try again.'}
    if (Get-Process -Name 'congac','congac-native','congac-pack','congac-native-make' -ErrorAction SilentlyContinue) {throw 'Close the game before installing an update.'}
    $paths = @('congac.exe','native\congac_native.dll','native\congac-native-make.exe','native\congac-pack.exe','bin\congac_controls.dll')
    if (Test-Path -LiteralPath (Join-Path $source 'congac.ico') -PathType Leaf) {$paths += 'congac.ico'}
    $paths += 'congac-launcher.exe'
    foreach ($path in $paths) {
        $from = Join-Path $source $path
        $to = Join-Path $root $path
        $old = Join-Path $backup $path
        if (!(Test-Path -LiteralPath $from -PathType Leaf) -or !(Test-Path -LiteralPath $to -PathType Leaf)) {throw "Missing $path"}
        [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($old))
        [IO.File]::Replace($from,$to,$old)
        $committed.Add($path)
    }
    "Updated $($committed.Count) program files. Rollback files at $backup" | Set-Content -LiteralPath $log -Encoding UTF8
} catch {
    $reason = $_.Exception.Message
    for ($i=$committed.Count-1;$i -ge 0;$i--) {
        $path=$committed[$i]
        [IO.File]::Replace((Join-Path $backup $path),(Join-Path $root $path),(Join-Path $source $path))
    }
    "Update not installed. $reason" | Set-Content -LiteralPath $log -Encoding UTF8
}
if (Test-Path -LiteralPath $launcher -PathType Leaf) {
    Start-Process -FilePath $launcher -WorkingDirectory $root
}
