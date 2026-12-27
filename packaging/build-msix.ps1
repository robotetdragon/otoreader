# Construit le paquet du Microsoft Store, après cargo build --release.
# Le paquet n'est pas signé : le Store le signe. Il ne s'installe donc pas tel quel.
# makeappx vient du SDK Windows, ou des outils d'Oto Player.
param([string]$Sortie = 'dist\dotreader-store.msix')
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path $PSScriptRoot -Parent)

$meta = cargo metadata --no-deps --format-version 1 | ConvertFrom-Json
$version = $meta.packages[0].version
if ($version -notmatch '^[1-9]\d*\.\d+\.\d+$') { throw "Le Store refuse la version $version : trois nombres, le premier différent de 0" }
$exe = Join-Path $meta.target_directory 'release\dotreader.exe'
if (-not (Test-Path $exe)) { throw "Lance d'abord : cargo build --release" }

$makeappx = @("${env:ProgramFiles(x86)}\Windows Kits\10\bin", "$env:USERPROFILE\.dotplayer-build\sdk") |
    Where-Object { Test-Path $_ } |
    ForEach-Object { Get-ChildItem $_ -Recurse -Filter makeappx.exe } |
    Where-Object FullName -match '\\x64\\' | Sort-Object FullName | Select-Object -Last 1
if (-not $makeappx) { throw 'makeappx.exe introuvable : installe le SDK Windows' }

$paquet = Join-Path $meta.target_directory 'msix'
if (Test-Path $paquet) { Remove-Item $paquet -Recurse -Force }
New-Item -ItemType Directory "$paquet\images", "$paquet\licences-polices" | Out-Null
Copy-Item $exe "$paquet\DotReader.exe"
Copy-Item LICENSE "$paquet\LICENSE.txt"
Copy-Item polices\OFL-*.txt "$paquet\licences-polices"
Copy-Item packaging\msix\images\*.png "$paquet\images"

$manifeste = [xml]::new()
$manifeste.Load((Resolve-Path packaging\msix\AppxManifest.xml).Path)
$manifeste.Package.Identity.Version = "$version.0"
$manifeste.Save("$paquet\AppxManifest.xml")
if ($manifeste.OuterXml -match 'Publisher="CN=A-REMPLACER"') {
    Write-Warning "Identité à remplacer dans packaging\msix\AppxManifest.xml : le Store refusera ce paquet"
}

New-Item -ItemType Directory -Force (Split-Path ([IO.Path]::GetFullPath((Join-Path (Get-Location) $Sortie)))) | Out-Null
& $makeappx.FullName pack /o /d $paquet /p $Sortie
if ($LASTEXITCODE -ne 0) { throw 'makeappx a échoué' }
Write-Output "$Sortie, version $version"
