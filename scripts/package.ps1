#requires -Version 7.0
param(
    [string]$Winc,
    [ValidatePattern('^(x86_64|aarch64)-(pc-windows-msvc|unknown-linux-gnu|apple-darwin)$')]
    [string]$Target,
    [switch]$WpBuild
)

$ErrorActionPreference = 'Stop'

function Get-ThirdPartyNotices($Packages) {
    # 仅合并完全相同的许可文本，保留每个依赖的署名。
    $texts = [System.Collections.Specialized.OrderedDictionary]::new([StringComparer]::Ordinal)
    foreach ($package in $Packages) {
        $label = "$($package.name) $($package.version)"
        "$label | $($package.license) | $($package.repository)"
        $dir = Split-Path -Parent $package.manifest_path
        $files = Get-ChildItem -LiteralPath $dir -File |
            Where-Object Name -Match '^(LICEN[CS]E|COPYING|COPYRIGHT|NOTICE|UNLICENSE)'
        foreach ($file in $files) {
            $body = [IO.File]::ReadAllText($file.FullName).Trim()
            $texts[$body] += @("$label ($($file.Name))")
        }
    }
    foreach ($entry in $texts.GetEnumerator()) {
        ''
        $entry.Value -join ', '
        ''
        $entry.Key
    }
}

Push-Location (Split-Path -Parent $PSScriptRoot)
try {
    $release = 'target/release'
    if ($Target) {
        $release = "target/$Target/release"
    } else {
        $Target = (rustc -vV | Select-String '^host: ').Line.Substring(6)
    }
    $platform = switch -Wildcard ($Target) {
        '*-pc-windows-msvc' { 'windows' }
        '*-unknown-linux-gnu' { 'linux' }
        '*-apple-darwin' { 'macos' }
        default { throw "Unsupported platform: $Target" }
    }
    $program = if ($platform -eq 'windows') { 'winc-3d.exe' } else { 'winc-3d' }
    $plugin = 'plugins/winc-3d'
    if ($WpBuild) {
        cargo build --release --locked
        if ($LASTEXITCODE -ne 0) { throw 'Cargo build failed' }
        New-Item -ItemType Directory -Force -Path "$plugin/.winc-bin/bin" | Out-Null
        Copy-Item -LiteralPath "$release/$program" -Destination "$plugin/.winc-bin/bin/$program" -Force
        return
    }
    $binary = Get-Item -LiteralPath "$release/$program"
    if ($platform -eq 'windows') {
        # 本机构建目录可能来自另一台机器，以 PE 文件头为准。
        $reader = [IO.BinaryReader]::new($binary.OpenRead())
        try {
            $reader.BaseStream.Position = 60
            $reader.BaseStream.Position = $reader.ReadInt32() + 4
            $detected = switch ($reader.ReadUInt16()) {
                0x8664 { 'x86_64-pc-windows-msvc' }
                0xaa64 { 'aarch64-pc-windows-msvc' }
                default { throw 'Expected an x64 or ARM64 Windows executable' }
            }
        } finally {
            $reader.Dispose()
        }
        if ($PSBoundParameters.ContainsKey('Target') -and $Target -ne $detected) {
            throw "Expected $Target but found $detected"
        }
        $Target = $detected
    }
    $arch = switch ($Target.Split('-')[0]) {
        'x86_64' { 'x64' }
        'aarch64' { 'arm64' }
        default { throw "Unsupported architecture: $Target" }
    }
    $metadata = cargo metadata --locked --format-version 1 --filter-platform $Target | ConvertFrom-Json -AsHashtable
    if ($LASTEXITCODE -ne 0) { throw 'Failed to read Cargo metadata' }
    $project = $metadata.packages | Where-Object id -EQ $metadata.resolve.root
    $manifest = Get-Content -Raw -Encoding UTF8 "$plugin/plugin.json" | ConvertFrom-Json -AsHashtable
    if ($project.version -cne $manifest.version) { throw 'Cargo and plugin versions must match' }

    # 市场将 ZIP 解压到 .winc-bin/。手动安装从 ZIP 根目录启动，避免再次下载。
    $folder = "target/$Target/plugin"
    New-Item -ItemType Directory -Force -Path "$folder/bin", dist | Out-Null
    $command = '${plugin:dir}/bin/' + $program
    $manifest.main = @{ command = "$command --winc" }
    $manifest.permissions = @(@{ kind = 'process'; command = $command })
    $manifest.contributes.commands[0].command = $command
    $manifest | ConvertTo-Json -Depth 16 | Set-Content -Encoding utf8 -LiteralPath "$folder/plugin.json"
    Copy-Item -LiteralPath $binary.FullName -Destination "$folder/bin/$program" -Force
    Copy-Item -LiteralPath "$plugin/LICENSE" -Destination "$folder/LICENSE" -Force
    $dependencies = $metadata.packages | Where-Object id -NE $project.id | Sort-Object name, version
    Get-ThirdPartyNotices $dependencies | Set-Content -Encoding utf8 -LiteralPath "$folder/LICENSE-THIRD-PARTY.txt"

    if (!$Winc -and $IsWindows -and $platform -eq 'windows') {
        $Winc = "$env:LOCALAPPDATA/Programs/winc/winc.exe"
    }
    $archive = "dist/winc-3d-$($manifest.version)-$platform-$arch.zip"
    $files = @('plugin.json', "bin/$program", 'LICENSE', 'LICENSE-THIRD-PARTY.txt')
    if ($Winc -and (Test-Path -LiteralPath $Winc -PathType Leaf)) {
        & $Winc plugin pack $folder -o $archive | Out-Host
        if ($LASTEXITCODE -ne 0) { throw 'Winc plugin pack failed' }
    } else {
        $zip = [IO.Compression.ZipArchive]::new([IO.File]::Create((Join-Path $PWD $archive)), 'Create')
        try {
            foreach ($file in $files) {
                $source = (Get-Item -LiteralPath "$folder/$file").FullName
                $entry = [IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $source, $file)
                if ($file -eq "bin/$program" -and $platform -ne 'windows') {
                    $entry.ExternalAttributes = 0x81ED0000  # Unix 普通文件，权限 0755
                }
            }
        } finally {
            $zip.Dispose()
        }
    }
    $zip = [IO.Compression.ZipFile]::OpenRead((Resolve-Path $archive))
    try {
        foreach ($file in $files) {
            if (!$zip.GetEntry($file).Length) { throw "Missing or empty package entry: $file" }
        }
        $mode = $zip.GetEntry("bin/$program").ExternalAttributes -shr 16
        if ($platform -ne 'windows' -and !($mode -band 0x49)) { throw 'Missing executable permission' }
    } finally {
        $zip.Dispose()
    }
    Get-Item -LiteralPath $archive
} finally {
    Pop-Location
}
