# Cognac Next: takes a COPY of your saves from another installation into this package's own data folder.
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File tools\import-saves.ps1 -From D:\CognacEngine-3060
#
# -From     the other installation's folder (the one that holds data\<title id>\saves), or its data folder.
# -Storage  also copy data\<title id>\storage (the title's own local storage: its settings and cloud cache).
# -Force    saves are here already: they are kept under a new name (saves.before-import-<time>), never deleted.
#
# The other installation is only read: nothing in it is moved, renamed or changed, so it keeps running as before
# and its saves stay where they are. From then on the two runtimes save apart: what you play in Cognac Next is not
# seen by the other one, and the other way round. (The two runtimes keep saves in the same layout, and this one
# tidies and migrates what it finds, which is why it never works on the other installation's own folder.)
# Close the game of both installations first.
param(
    [Parameter(Mandatory = $true)][string]$From,
    [switch]$Storage, [switch]$Force
)
$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $PSScriptRoot
$data = Join-Path $here 'data'
$ownMark = '.cognac-next'

$source = (Resolve-Path -LiteralPath $From).ProviderPath.TrimEnd('\')
if (Test-Path -LiteralPath (Join-Path $source 'data') -PathType Container) { $source = Join-Path $source 'data' }
$full = [IO.Path]::GetFullPath($source).TrimEnd('\')
$mine = [IO.Path]::GetFullPath($here).TrimEnd('\')
if ($full.Equals($mine, [StringComparison]::OrdinalIgnoreCase) -or $full.StartsWith($mine + '\', [StringComparison]::OrdinalIgnoreCase)) {
    throw "-From is this package itself: $source"
}
$titles = @(Get-ChildItem -LiteralPath $source -Directory | Where-Object { $_.Name -match '^[0-9A-Fa-f]{8}$' -and (Test-Path -LiteralPath (Join-Path $_.FullName 'saves') -PathType Container) })
if (-not $titles.Count) { throw "no data\<title id>\saves under $source" }

# Neither game may be running: a save being written would be copied half.
foreach ($root in @($here, (Split-Path -Parent $source))) {
    $lock = Join-Path $root 'logs\runtime.lock'
    if (Test-Path -LiteralPath $lock -PathType Leaf) {
        try {
            $held = [IO.File]::Open($lock, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::None)
            $held.Dispose()
        } catch [IO.IOException] {
            throw "The game of $root is running (its logs\runtime.lock is held). Close it first."
        }
    }
}

function Measure-Tree([string]$dir) {
    $files = @(Get-ChildItem -LiteralPath $dir -Recurse -File -Force)
    $bytes = ($files | Measure-Object -Property Length -Sum).Sum
    if ($null -eq $bytes) { $bytes = 0 }
    return @{ files = $files.Count; bytes = [long]$bytes }
}
function Copy-Tree([string]$from, [string]$to) {
    New-Item -ItemType Directory -Force $to | Out-Null
    # /E every folder, /COPY:DAT data and times; no /MOV, no /PURGE, no /MIR: the source is only read.
    & "$env:SystemRoot\System32\robocopy.exe" $from $to /E /COPY:DAT /DCOPY:DAT /R:1 /W:1 /NP /NFL /NDL /NJH /NJS | Out-Null
    if ($LASTEXITCODE -ge 8) { throw "copying $from failed (robocopy $LASTEXITCODE)" }
    $a = Measure-Tree $from
    $b = Measure-Tree $to
    if ($a.files -ne $b.files -or $a.bytes -ne $b.bytes) { throw "the copy of $from is not complete: $($b.files) of $($a.files) files" }
    foreach ($file in Get-ChildItem -LiteralPath $from -Recurse -File -Force) {
        $twin = Join-Path $to $file.FullName.Substring($from.Length).TrimStart('\')
        if ((Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash -ne (Get-FileHash -LiteralPath $twin -Algorithm SHA256).Hash) {
            throw "the copy of $($file.FullName) differs from it"
        }
    }
    return $a
}

New-Item -ItemType Directory -Force $data | Out-Null
$stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
foreach ($title in $titles) {
    $parts = @('saves')
    if ($Storage -and (Test-Path -LiteralPath (Join-Path $title.FullName 'storage') -PathType Container)) { $parts += 'storage' }
    foreach ($part in $parts) {
        $from = Join-Path $title.FullName $part
        $to = Join-Path (Join-Path $data $title.Name.ToUpperInvariant()) $part
        if ((Test-Path -LiteralPath $to) -and @(Get-ChildItem -LiteralPath $to -Force).Count) {
            if (-not $Force) { throw "$to holds $part already. With -Force they are kept as $part.before-import-$stamp and the copy takes their place." }
            Rename-Item -LiteralPath $to -NewName "$part.before-import-$stamp"
        }
        $done = Copy-Tree $from $to
        Write-Host "$($title.Name) ${part}: $($done.files) files, $($done.bytes) bytes copied from $from"
    }
}
$mark = Join-Path $data $ownMark
if (-not (Test-Path -LiteralPath $mark -PathType Leaf)) {
    [IO.File]::WriteAllText($mark, "This folder belongs to Cognac Next (the experimental runtime built from VODKA v0.7.4).`r`nbin\launch.ps1 refuses a data folder without this file.`r`n", (New-Object Text.UTF8Encoding($false)))
}
Write-Host "Done. $source was only read; its saves are unchanged. Cognac Next now saves into $data."
