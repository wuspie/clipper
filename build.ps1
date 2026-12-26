# Assembles the finished folder dist\Clipper. OBS is downloaded once, from its official GitHub.
# With -Release it makes the archive to give to others, dist\Clipper-v<version>.zip, in a folder of its own, dist\release:
# dist\Clipper holds the settings and the clip list of whoever builds, and Clipper may be running from there.
# Beside the archive it puts update.txt, by which Clipper learns of a new version and checks the signature.
# With -NewKey it makes, once, the pair of keys for this signature.
param([switch]$Release, [switch]$NewKey)
$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot

# The private key is kept outside of the project. On GitHub it comes in the variable CLIPPER_UPDATE_KEY.
$keyFile = "$env:USERPROFILE\.clipper\update.key"
$pubFile = "$root\app\assets\update.pub"

function ConvertTo-Hex($bytes) { [BitConverter]::ToString($bytes).Replace('-', '').ToLower() }

function Get-UpdateKey {
    $text = $env:CLIPPER_UPDATE_KEY
    if (-not $text -and (Test-Path $keyFile)) { $text = [IO.File]::ReadAllText($keyFile) }
    if (-not $text) { throw 'There is no key to sign updates with. Make one: build.ps1 -NewKey' }
    $key = [Security.Cryptography.CngKey]::Import([Convert]::FromBase64String($text.Trim()), [Security.Cryptography.CngKeyBlobFormat]::EccPrivateBlob)
    # Nobody could install a release signed with another key.
    $public = ConvertTo-Hex $key.Export([Security.Cryptography.CngKeyBlobFormat]::EccPublicBlob)
    if ($public -ne [IO.File]::ReadAllText($pubFile).Trim()) { throw "The key does not match $pubFile" }
    $key
}

# Writes the version, the size and the checksum of the archive into a file, and their signature as its second line.
function Write-Update($zip, $number, $key, $file) {
    $about = '{{"version":{0},"size":{1},"sha256":"{2}"}}' -f $number, (Get-Item $zip).Length, (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()
    $signer = New-Object Security.Cryptography.ECDsaCng($key)
    $signer.HashAlgorithm = [Security.Cryptography.CngAlgorithm]::Sha256
    $signature = ConvertTo-Hex $signer.SignData([Text.Encoding]::UTF8.GetBytes($about))
    [IO.File]::WriteAllText($file, "$about`n$signature`n")
}

if ($NewKey) {
    if ((Test-Path $keyFile) -or [IO.File]::ReadAllText($pubFile).Trim()) { throw "There is a key already: $keyFile. With a new one, earlier versions would not accept updates." }
    $how = New-Object Security.Cryptography.CngKeyCreationParameters
    $how.ExportPolicy = 'AllowPlaintextExport'
    # NullString and not $null, which PowerShell turns into an empty name, and the key stays in the store of Windows.
    $key = [Security.Cryptography.CngKey]::Create([Security.Cryptography.CngAlgorithm]::ECDsaP256, [NullString]::Value, $how)
    New-Item -ItemType Directory -Force (Split-Path $keyFile) | Out-Null
    [IO.File]::WriteAllText($keyFile, [Convert]::ToBase64String($key.Export([Security.Cryptography.CngKeyBlobFormat]::EccPrivateBlob)))
    [IO.File]::WriteAllText($pubFile, (ConvertTo-Hex $key.Export([Security.Cryptography.CngKeyBlobFormat]::EccPublicBlob)))
    "Private key: $keyFile. Keep a copy of it and show it to nobody."
    "Public key: $pubFile. It has to be committed."
    exit 0
}
# Before the build, so as not to wait for it in vain.
if ($Release) { $key = Get-UpdateKey }
# The build runs code of the libraries, which has no need to see the key.
Remove-Item Env:\CLIPPER_UPDATE_KEY -ErrorAction SilentlyContinue

$version = '33.0.3'
$sha = '18a68c325adbda6f6082d5281021a8d1e35a6432842800618e8690b71925c107'
$obs = "$root\vendor\obs-full"

if (-not (Test-Path "$obs\bin\64bit\obs.dll")) {
    New-Item -ItemType Directory -Force "$root\vendor\dl" | Out-Null
    $zip = "$root\vendor\dl\OBS-Studio-$version-Windows-x64.zip"
    if (-not (Test-Path $zip)) {
        $ProgressPreference = 'SilentlyContinue'
        Invoke-WebRequest "https://github.com/obsproject/obs-studio/releases/download/$version/OBS-Studio-$version-Windows-x64.zip" -OutFile $zip
    }
    if ((Get-FileHash $zip -Algorithm SHA256).Hash -ne $sha) { throw "Wrong checksum of $zip" }
    Expand-Archive $zip $obs -Force
}

# Writes the licenses of all Rust libraries that get into the programs into a file.
function Write-CrateLicenses($file) {
    $before = [Console]::OutputEncoding
    [Console]::OutputEncoding = [Text.Encoding]::UTF8
    try { $json = cargo metadata --format-version 1 --locked --filter-platform x86_64-pc-windows-msvc --manifest-path "$root\Cargo.toml" }
    finally { [Console]::OutputEncoding = $before }
    if ($LASTEXITCODE) { throw 'Could not get the list of libraries' }
    $meta = $json | ConvertFrom-Json
    $nodes = @{}; foreach ($n in $meta.resolve.nodes) { $nodes[$n.id] = $n }
    $seen = @{}; $queue = New-Object Collections.Queue
    foreach ($id in $meta.workspace_members) { $queue.Enqueue($id) }
    while ($queue.Count) {
        $id = $queue.Dequeue()
        if ($seen[$id]) { continue }
        $seen[$id] = $true
        # Ordinary dependencies have a kind without a name: those only for building and tests do not get into the programs.
        foreach ($d in $nodes[$id].deps) { if ($d.dep_kinds | Where-Object { $null -eq $_.kind }) { $queue.Enqueue($d.pkg) } }
    }
    $list = New-Object Text.StringBuilder
    $texts = New-Object Text.StringBuilder
    $numbers = @{}
    $apache = $null
    $missing = @()
    foreach ($p in $meta.packages | Where-Object { $seen[$_.id] -and $_.id -notin $meta.workspace_members } | Sort-Object name, version) {
        $own = @()
        $found = Get-ChildItem (Split-Path $p.manifest_path) -File | Where-Object Name -Match '^(licen[sc]e|copying|copyright|notice|unlicense)' | Sort-Object Name
        foreach ($f in $found) {
            $text = [IO.File]::ReadAllText($f.FullName).Replace("`r`n", "`n").Trim()
            if (-not $numbers[$text]) {
                $numbers[$text] = $numbers.Count + 1
                [void]$texts.Append("`n`n===== [$($numbers[$text])] =====`n`n$text")
            }
            if (-not $apache -and $p.license -eq 'Apache-2.0' -and $f.Name -match '^license') { $apache = $numbers[$text] }
            $own += $numbers[$text]
        }
        $line = "$($p.name) $($p.version), $($p.license), $($p.repository)"
        if ($own) { [void]$list.Append("$line [$($own -join ', ')]`n") }
        elseif ($p.license -match 'Apache-2\.0') { [void]$list.Append("$line [APACHE]`n") }
        else { $missing += $p.name }
    }
    if ($missing -or -not $apache) { throw "No license text: $missing" }
    $head = "Libraries in clipper.exe and clipper-rec.exe. The numbers are those of the license texts below.`n`n"
    [IO.File]::WriteAllText($file, ($head + $list.ToString().Replace('[APACHE]', "[$apache]") + $texts.ToString() + "`n").Replace("`n", "`r`n"))
}

# Paths of the sources get into the programs along with the name of the Windows user, so their start is replaced.
$before = $env:CARGO_ENCODED_RUSTFLAGS
$env:CARGO_ENCODED_RUSTFLAGS = "--remap-path-prefix=$env:USERPROFILE=~", "--remap-path-prefix=$root=clipper" -join [char]0x1f
try { cargo build --release --locked --manifest-path "$root\Cargo.toml" }
finally { $env:CARGO_ENCODED_RUSTFLAGS = $before }
if ($LASTEXITCODE) { throw 'The build failed' }

$app = "$root\dist\Clipper"
if ($Release) {
    $app = "$root\dist\release\Clipper"
    if (Test-Path $app) { Remove-Item $app -Recurse -Force }
}
$bin = "$app\engine\bin\64bit"
New-Item -ItemType Directory -Force $bin, "$app\engine\core", "$app\engine\data" | Out-Null

# Only the engine: without the Qt interface, the browser, scripts and debug files.
$files = 'obs.dll', 'libobs-d3d11.dll', 'libobs-winrt.dll', 'obs-ffmpeg-mux.exe', 'obs-nvenc-test.exe',
    'obs-amf-test.exe', 'obs-qsv-test.exe', 'w32-pthreads.dll', 'zlib.dll', 'libx264-164.dll', 'librist.dll',
    'srt.dll', 'libcurl.dll', 'avcodec-62.dll', 'avdevice-62.dll', 'avfilter-11.dll', 'avformat-62.dll',
    'avutil-60.dll', 'swresample-6.dll', 'swscale-9.dll'
foreach ($f in $files) { Copy-Item "$obs\bin\64bit\$f" $bin -Force }
robocopy "$obs\data\libobs" "$app\engine\data\libobs" /MIR /NFL /NDL /NJH /NJS | Out-Null
foreach ($p in 'win-capture', 'win-wasapi', 'obs-ffmpeg', 'obs-nvenc', 'obs-qsv11', 'obs-x264') {
    robocopy "$obs\core\$p" "$app\engine\core\$p" /MIR /XF *.pdb /NFL /NDL /NJH /NJS | Out-Null
}
Copy-Item "$root\target\release\clipper-rec.exe" $bin -Force
if (Test-Path "$root\target\release\clipper.exe") { Copy-Item "$root\target\release\clipper.exe" $app -Force }
Copy-Item "$root\README.md", "$root\LICENSE-OBS.txt", "$root\LICENSE-Inter.txt" $app -Force
Copy-Item "$root\LICENSE" "$app\LICENSE.txt" -Force
Copy-Item "$(rustc --print sysroot)\share\doc\rust\COPYRIGHT-library.html" "$app\LICENSES-Rust.html" -Force
Write-CrateLicenses "$app\LICENSES-libraries.txt"
$size = (Get-ChildItem $app -Recurse -File | Measure-Object Length -Sum).Sum / 1MB
"Done: $app ({0:N0} MB)" -f $size
if ($Release) {
    $number = (Get-Item "$app\clipper.exe").VersionInfo.ProductVersion
    $zip = "$root\dist\Clipper-v$number.zip"
    if (Test-Path $zip) { Remove-Item $zip -Force }
    # Compress-Archive of Windows PowerShell writes paths with backslashes, which not every program understands.
    & "$env:SystemRoot\System32\tar.exe" -a -c -f $zip -C "$root\dist\release" Clipper
    if ($LASTEXITCODE) { throw 'The archive was not made' }
    Write-Update $zip $number $key "$root\dist\update.txt"
    "Archive: $zip ({0:N0} MB)" -f ((Get-Item $zip).Length / 1MB)
}
exit 0
