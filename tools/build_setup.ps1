param([Parameter(Mandatory)][string]$Archive)
$ErrorActionPreference = 'Stop'
$package = Get-Item -LiteralPath $Archive
if ($package.Name -notmatch '^Cognac-(\d+\.\d+\.\d+)-(win64-portable|with-runtime-\d+\.\d+\.\d+\.\d+-win64)\.zip$') { throw 'Choose a Cognac portable or bundled package.' }
$bundle = $Matches[2].StartsWith('with-runtime-')
$label = if ($bundle) { 'City included' } else { 'Launcher only' }
$version = $Matches[1]
$hash = (Get-FileHash -LiteralPath $package.FullName -Algorithm SHA256).Hash
$source = Get-Content -LiteralPath "$PSScriptRoot\Setup.cs" -Raw -Encoding UTF8
$temp = Join-Path $env:TEMP ("cognac-" + [Guid]::NewGuid().ToString('N') + ".cs")
$name = if ($bundle) { "Cognac-Desktop-$version-setup.exe" } else { "Cognac-$version-win64-setup.exe" }
$exe = Join-Path $package.DirectoryName $name
$icon = Join-Path $PSScriptRoot '..\launcher\cognac\web\img\desktop.ico'
try {
    [IO.File]::WriteAllText($temp,$source.Replace('@SHA@',$hash).Replace('@VERSION@',$version).Replace('@EDITION@',$label),[Text.Encoding]::UTF8)
    & "$env:WINDIR\Microsoft.NET\Framework64\v4.0.30319\csc.exe" /nologo /target:winexe /platform:x64 /optimize+ /r:System.IO.Compression.dll /r:System.Windows.Forms.dll /r:System.Drawing.dll "/win32icon:$icon" "/resource:$($package.FullName),launcher.zip" "/out:$exe" $temp
    if ($LASTEXITCODE -ne 0) { throw "Installer compilation failed" }
    Get-FileHash -LiteralPath $exe
} finally {
    [IO.File]::Delete($temp)
}
