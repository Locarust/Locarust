# Builds the Locarust installer; with -Publish it also creates the GitHub release.
#   powershell -ExecutionPolicy Bypass -File scripts\build-release.ps1 [-Publish]
#
# Service versions come from runtime\bin (the same ones tested during development).
# ponytail: versions are packaged from the local folder; the installer could carry only the exe and let the catalog download the rest.
param([switch]$Publish)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
Set-Location $root

$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
$dist = Join-Path $root 'dist'
$stage = Join-Path $dist 'stage'
$setup = Join-Path $dist "Locarust-$version-setup.exe"

cargo build --release
if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }

if (Test-Path $stage) { Remove-Item $stage -Recurse -Force }
New-Item -ItemType Directory -Force $stage | Out-Null
Copy-Item target\release\locarust.exe $stage

# Service versions; development and debug files stay out of the package.
# ionCube and Xdebug are downloaded (and verified) when switched on, never shipped.
$skip = @('*.lib', '*.pdb', '*-debug.dll', '*.ilk', '*.exp', 'ioncube_loader_*.dll', 'php_xdebug.dll')
# Only the core components ship; everything else is downloaded from the Components tab.
foreach ($service in Get-ChildItem runtime\bin -Directory | Where-Object { $_.Name -in @('nginx', 'php', 'mysql') }) {
    foreach ($ver in Get-ChildItem $service.FullName -Directory) {
        $dest = Join-Path $stage "bin\$($service.Name)\$($ver.Name)"
        robocopy $ver.FullName $dest /E /NFL /NDL /NJH /NJS /NP /XF $skip /XD include docs logs temp mysql-test | Out-Null
        if ($LASTEXITCODE -ge 8) { throw "robocopy failed: $($ver.FullName)" }
    }
}
$global:LASTEXITCODE = 0

$iscc = @("$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe", "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe") |
    Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) { throw 'Inno Setup 6 not found: winget install JRSoftware.InnoSetup' }
& $iscc /Q "/DAppVersion=$version" "/DStage=$stage" "/DOutDir=$dist" "/DRoot=$root" installer\locarust.iss
if ($LASTEXITCODE -ne 0) { throw 'ISCC failed' }

$hash = (Get-FileHash $setup -Algorithm SHA256).Hash.ToLower()
"{0}  ({1:N1} MB)`nSHA-256: {2}" -f $setup, ((Get-Item $setup).Length / 1MB), $hash

if ($Publish) {
    $notes = Join-Path $dist 'notes.md'
    if (-not (Test-Path $notes)) { throw "Release notes missing: $notes" }
    gh release create "v$version" $setup --repo Locarust/Locarust --title "Locarust v$version" --notes-file $notes
    if ($LASTEXITCODE -ne 0) { throw 'gh release create failed' }

    # winget: this version's manifests (installer\winget) as a pull request to microsoft/winget-pkgs,
    # from the publisher's fork of it (gh repo fork microsoft/winget-pkgs --clone=false, once).
    $id = 'Megabre.Locarust'; $branch = "$id-$version"
    $me = gh api user --jq .login
    $base = gh api repos/microsoft/winget-pkgs/git/ref/heads/master --jq .object.sha
    gh api "repos/$me/winget-pkgs/git/refs" -f "ref=refs/heads/$branch" -f "sha=$base" | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'winget: branch failed' }
    foreach ($f in Get-ChildItem installer\winget\*.yaml) {
        $text = [IO.File]::ReadAllText($f.FullName).Replace('{version}', $version).Replace('{sha256}', $hash.ToUpper()).Replace('{date}', (Get-Date -Format yyyy-MM-dd))
        $content = [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($text))
        gh api -X PUT "repos/$me/winget-pkgs/contents/manifests/m/Megabre/Locarust/$version/$($f.Name)" -f "message=New version: $id version $version" -f "branch=$branch" -f "content=$content" | Out-Null
        if ($LASTEXITCODE -ne 0) { throw "winget: upload failed: $($f.Name)" }
    }
    gh pr create -R microsoft/winget-pkgs --head "${me}:$branch" --base master --title "New version: $id version $version" --body "Locarust ${version}: https://github.com/Locarust/Locarust/releases/tag/v$version"
    if ($LASTEXITCODE -ne 0) { throw 'winget: pull request failed' }
}
