#requires -Version 7.0
# dist 中的文件来自已发布的 Release，重跑时以实际下载内容为准。
$ErrorActionPreference = 'Stop'
$path = 'plugins/winc-3d/plugin.json'
$manifest = Get-Content -Raw -Encoding utf8 -LiteralPath $path | ConvertFrom-Json -AsHashtable
$tag = $env:GITHUB_REF_NAME
$repository = $env:GITHUB_REPOSITORY
if (!$repository -or $tag -cne "v$($manifest.version)") { throw 'Invalid repository or release tag' }

$binaries = [ordered]@{}
foreach ($platform in 'windows', 'linux', 'macos') {
    $program = if ($platform -eq 'windows') { 'bin/winc-3d.exe' } else { 'bin/winc-3d' }
    $command = '${plugin:dir}/.winc-bin/' + $program
    if ($manifest.main.command[$platform] -cne "$command --winc" -or
        $manifest.contributes.commands[0].command[$platform] -cne $command -or
        $command -cnotin $manifest.permissions.command) {
        throw "Invalid plugin commands for $platform"
    }
    foreach ($arch in 'x64', 'arm64') {
        $target = "$platform-$arch"
        $name = "winc-3d-$($manifest.version)-$target.zip"
        $file = Get-Item -LiteralPath "dist/$name"
        if ($file.Length -gt 256MB) { throw "$name exceeds the Winc package limit" }
        $zip = [IO.Compression.ZipFile]::OpenRead($file.FullName)
        try {
            $entry = $zip.GetEntry($program)
            if (!$entry.Length) { throw "Missing $program in $name" }
            if ($platform -ne 'windows' -and !(($entry.ExternalAttributes -shr 16) -band 0x49)) {
                throw "Missing executable permission in $name"
            }
            $reader = [IO.StreamReader]::new($zip.GetEntry('plugin.json').Open())
            try {
                $packed = $reader.ReadToEnd() | ConvertFrom-Json
            } finally {
                $reader.Dispose()
            }
            if ($packed.id -cne $manifest.id -or $packed.version -cne $manifest.version -or $packed.main.binaries) {
                throw "Invalid embedded manifest in $name"
            }
        } finally {
            $zip.Dispose()
        }
        $binaries[$target] = [ordered]@{
            url = "https://github.com/$repository/releases/download/$tag/$name"
            sha256 = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
            size = $file.Length
        }
    }
}
$manifest.main.binaries = $binaries
$manifest | ConvertTo-Json -Depth 16 | Set-Content -LiteralPath $path -Encoding utf8
