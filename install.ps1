# Installs the newest CastUnion release for you alone, without administrator rights:
#   irm https://raw.githubusercontent.com/Lolig4/castunion/main/install.ps1 | iex
& {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
    $from = 'https://github.com/Lolig4/castunion/releases/latest/download'
    $file = 'castunion-install-windows-x86_64.exe'
    if ($env:PROCESSOR_ARCHITECTURE -ne 'AMD64') { throw "castunion: there is no ready-made castunion for $env:PROCESSOR_ARCHITECTURE" }

    $tmp = Join-Path ([IO.Path]::GetTempPath()) ("castunion-" + [guid]::NewGuid())
    New-Item -ItemType Directory -Path $tmp | Out-Null
    try {
        $sums = (Invoke-WebRequest -UseBasicParsing "$from/castunion-SHA256SUMS.txt").Content
        if ($sums -is [byte[]]) { $sums = [Text.Encoding]::UTF8.GetString($sums) }
        $line = $sums -split "`n" | Where-Object { $_ -match "^([0-9a-f]{64}) [ *]$([regex]::Escape($file))\s*$" } | Select-Object -First 1
        if (-not $line) { throw "castunion: the newest release has no $file" }
        $sum = $line.Substring(0, 64)

        Write-Host "Downloading $file"
        $exe = Join-Path $tmp $file
        Invoke-WebRequest -UseBasicParsing "$from/$file" -OutFile $exe
        if ((Get-FileHash -Algorithm SHA256 $exe).Hash -ne $sum.ToUpper()) {
            throw 'castunion: the download has the wrong checksum, so nothing was installed'
        }
        & $exe --quiet
        if ($LASTEXITCODE -ne 0) { throw 'castunion: the installation did not finish' }
    } finally {
        Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
    }
}
