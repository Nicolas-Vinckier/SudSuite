<#
Prépare le paquet MSIX pour le Microsoft Store. Rien n'est envoyé ni signé : le
Store signe lui-même le paquet après l'avoir validé.

Les trois valeurs d'identité se trouvent dans Partner Center, page « Identité du
produit ». Sans elles, le paquet sert seulement aux essais.
#>
param(
    [string]$Programs = "$PSScriptRoot\..\target\release",
    [string]$Output = "$PSScriptRoot\..\target\store",
    [string]$Name = $env:STORE_NAME,
    [string]$Publisher = $env:STORE_PUBLISHER,
    [string]$PublisherName = $env:STORE_PUBLISHER_NAME,
    [string]$DisplayName = $env:STORE_DISPLAY_NAME,
    # Dossier contenant makeappx.exe et makepri.exe.
    [string]$Tools
)
$ErrorActionPreference = 'Stop'

function Invoke-Tool([string]$Tool, [string[]]$Arguments) {
    $text = & (Join-Path $Tools $Tool) @Arguments
    if ($LASTEXITCODE -ne 0) {
        throw "$Tool a échoué :`n$($text -join "`n")"
    }
}

if (-not $Tools) {
    $kits = "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.*\x64\makeappx.exe"
    $found = Get-Item $kits -ErrorAction SilentlyContinue |
        Sort-Object { [version]$_.Directory.Parent.Name } | Select-Object -Last 1
    if (-not $found) { throw 'SDK Windows introuvable : installez-le ou indiquez -Tools.' }
    $Tools = $found.DirectoryName
}
$given = @($Name, $Publisher, $PublisherName | Where-Object { $_ }).Count
if ($given -eq 0) {
    Write-Warning "Identité du Store absente : ce paquet d'essai sera refusé par Partner Center."
    $Name, $Publisher, $PublisherName = 'SudSuite.Essai', 'CN=SudSuite Essai', 'Nicolas Vinckier'
} elseif ($given -ne 3) {
    throw "Identité du Store incomplète : il faut Name, Publisher et PublisherName."
}
if (-not $DisplayName) { $DisplayName = 'SudSuite' }

$cargo = Get-Content "$PSScriptRoot\..\Cargo.toml" -Raw
if ($cargo -notmatch '(?m)^version = "(\d+\.\d+\.\d+)"') { throw 'Version introuvable dans Cargo.toml.' }
$version = $Matches[1]

$layout = Join-Path $Output 'layout'
if (Test-Path $layout) { Remove-Item $layout -Recurse -Force }
New-Item $layout -ItemType Directory -Force | Out-Null
$layout = (Resolve-Path $layout).Path
$Output = (Resolve-Path $Output).Path
Copy-Item "$Programs\sudsuite-fenetre.exe", "$Programs\sudsuite.exe" $layout
Copy-Item "$PSScriptRoot\Assets" $layout -Recurse

$manifest = [IO.File]::ReadAllText("$PSScriptRoot\AppxManifest.xml")
$values = @{
    Name = $Name; Publisher = $Publisher; PublisherName = $PublisherName
    DisplayName = $DisplayName
    # Le Store se réserve le quatrième nombre.
    Version = "$version.0"
}
foreach ($key in $values.Keys) {
    $manifest = $manifest.Replace("{$key}", [Security.SecurityElement]::Escape($values[$key]))
}
[IO.File]::WriteAllText("$layout\AppxManifest.xml", $manifest)

# L'index permet à Windows de choisir le logo adapté à l'écran.
$config = Join-Path $Output 'priconfig.xml'
Invoke-Tool makepri.exe @('createconfig', '/cf', $config, '/dq', 'fr-FR', '/pv', '10.0.0', '/o')
$xml = [xml][IO.File]::ReadAllText($config)
# Sans cela, les grands logos partiraient dans des paquets séparés.
$packaging = $xml.SelectSingleNode('/resources/packaging')
if ($packaging) { [void]$packaging.ParentNode.RemoveChild($packaging) }
$xml.Save($config)
Invoke-Tool makepri.exe @('new', '/pr', $layout, '/cf', $config, '/mn', "$layout\AppxManifest.xml",
    '/of', "$layout\resources.pri", '/o')

$package = Join-Path $Output "SudSuite-$version-x64.msix"
Invoke-Tool makeappx.exe @('pack', '/d', $layout, '/p', $package, '/o')
Write-Output $package
