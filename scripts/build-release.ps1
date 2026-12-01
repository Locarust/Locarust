# Locarust kurulum paketini üretir; -Publish verilirse GitHub'da sürüm yayımlar.
#   powershell -ExecutionPolicy Bypass -File scripts\build-release.ps1 [-Publish]
#
# Servis sürümleri runtime\bin altından alınır (geliştirmede test edilenlerin aynısı).
# ponytail: sürümler yerel klasörden paketleniyor; indirici gelince kurulum yalnızca exe'yi taşıyabilir.
param([switch]$Publish)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
Set-Location $root

$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
$dist = Join-Path $root 'dist'
$stage = Join-Path $dist 'stage'
$setup = Join-Path $dist "Locarust-$version-setup.exe"

cargo build --release
if ($LASTEXITCODE -ne 0) { throw 'cargo build başarısız' }

if (Test-Path $stage) { Remove-Item $stage -Recurse -Force }
New-Item -ItemType Directory -Force $stage | Out-Null
Copy-Item target\release\locarust.exe $stage

# Servis sürümleri; geliştirme/hata ayıklama dosyaları pakete girmez.
$skip = @('*.lib', '*.pdb', '*-debug.dll', '*.ilk', '*.exp')
# Pakete yalnızca temel bileşenler girer; diğerleri programın Bileşenler sekmesinden indirilir.
foreach ($service in Get-ChildItem runtime\bin -Directory | Where-Object { $_.Name -in @('nginx', 'php', 'mysql') }) {
    foreach ($ver in Get-ChildItem $service.FullName -Directory) {
        $dest = Join-Path $stage "bin\$($service.Name)\$($ver.Name)"
        robocopy $ver.FullName $dest /E /NFL /NDL /NJH /NJS /NP /XF $skip /XD include docs logs temp mysql-test | Out-Null
        if ($LASTEXITCODE -ge 8) { throw "robocopy başarısız: $($ver.FullName)" }
    }
}
$global:LASTEXITCODE = 0

$iscc = @("$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe", "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe") |
    Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) { throw 'Inno Setup 6 bulunamadı: winget install JRSoftware.InnoSetup' }
& $iscc /Q "/DAppVersion=$version" "/DStage=$stage" "/DOutDir=$dist" "/DRoot=$root" installer\locarust.iss
if ($LASTEXITCODE -ne 0) { throw 'ISCC başarısız' }

$hash = (Get-FileHash $setup -Algorithm SHA256).Hash.ToLower()
"{0}  ({1:N1} MB)`nSHA-256: {2}" -f $setup, ((Get-Item $setup).Length / 1MB), $hash

if ($Publish) {
    $notes = Join-Path $dist 'notes.md'
    if (-not (Test-Path $notes)) { throw "Sürüm notları eksik: $notes" }
    gh release create "v$version" $setup --repo slaweally/Locarust --title "Locarust v$version" --notes-file $notes
    if ($LASTEXITCODE -ne 0) { throw 'gh release create başarısız' }
}
