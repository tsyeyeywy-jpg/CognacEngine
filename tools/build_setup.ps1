param([Parameter(Mandatory)][string]$Archive)
$ErrorActionPreference = 'Stop'
$package = Get-Item -LiteralPath $Archive
if ($package.Name -notmatch '^Cognac-(\d+\.\d+\.\d+)-win64-portable\.zip$') { throw 'Choose a launcher-only package.' }
$version = $Matches[1]
$hash = (Get-FileHash -LiteralPath $package.FullName -Algorithm SHA256).Hash
$source = Get-Content -LiteralPath "$PSScriptRoot\Setup.cs" -Raw -Encoding UTF8
$temp = Join-Path $env:TEMP ("cognac-" + [Guid]::NewGuid().ToString('N') + ".cs")
$exe = Join-Path $package.DirectoryName "Cognac-$version-win64-setup.exe"
$icon = Join-Path $PSScriptRoot '..\launcher\cognac\web\img\cognac.ico'
try {
    [IO.File]::WriteAllText($temp,$source.Replace('@SHA@',$hash).Replace('@VERSION@',$version),[Text.Encoding]::UTF8)
    & "$env:WINDIR\Microsoft.NET\Framework64\v4.0.30319\csc.exe" /nologo /target:winexe /platform:x64 /optimize+ /r:System.IO.Compression.dll /r:System.Windows.Forms.dll /r:System.Drawing.dll "/win32icon:$icon" "/resource:$($package.FullName),launcher.zip" "/out:$exe" $temp
    if ($LASTEXITCODE -ne 0) { throw "Installer compilation failed" }
    Get-FileHash -LiteralPath $exe
} finally {
    if (Test-Path -LiteralPath $temp) { Remove-Item -LiteralPath $temp }
}
