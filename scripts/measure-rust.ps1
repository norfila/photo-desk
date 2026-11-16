param(
    [string]$Executable = '',
    [string[]]$Images = @(),
    [ValidateRange(1, 30)][int]$Runs = 5,
    [string]$OutputDirectory = ''
)
$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent $PSScriptRoot
if (-not $Executable) { $Executable = Join-Path $projectRoot 'dist\Photo viewer Rust\Photo viewer.exe' }
$Executable = (Resolve-Path -LiteralPath $Executable).Path
if (-not $Images.Count) {
    $Images = @(
        (Join-Path $projectRoot '.benchmark-fixtures\v1-jpeg-24mp.jpg'),
        (Join-Path $projectRoot '.benchmark-fixtures\v1-jpeg-48mp.jpg'),
        (Join-Path $projectRoot '.benchmark-fixtures\v1-jpeg-96mp.jpg'),
        (Join-Path $projectRoot 'tests\local-fixtures\iss030e122639.NEF')
    ) | Where-Object { Test-Path -LiteralPath $_ }
}
$Images = @($Images | ForEach-Object { (Resolve-Path -LiteralPath $_).Path })
if (-not $Images.Count) { throw 'Supply at least one image using -Images.' }
if (-not $OutputDirectory) { $OutputDirectory = Join-Path $projectRoot 'artifacts\rust-process-measurements' }
$OutputDirectory = [IO.Path]::GetFullPath($OutputDirectory)
New-Item -ItemType Directory -Path $OutputDirectory -Force | Out-Null

function Get-Median([double[]]$Values) {
    $sorted = @($Values | Sort-Object)
    if ($sorted.Count % 2) { return $sorted[[int][Math]::Floor($sorted.Count / 2)] }
    return ($sorted[$sorted.Count / 2 - 1] + $sorted[$sorted.Count / 2]) / 2
}
function Milliseconds([long]$Counter, [long]$Start, [long]$Frequency) {
    return ($Counter - $Start) * 1000.0 / $Frequency
}
$samples = @()
for ($imageIndex = 0; $imageIndex -lt $Images.Count; $imageIndex++) {
    $image = $Images[$imageIndex]
    # One omitted warm-up launch per image warms the file cache and codec libraries.
    for ($round = 0; $round -le $Runs; $round++) {
        $recordPath = Join-Path $OutputDirectory ("image-{0}-run-{1}.json" -f ($imageIndex + 1), $round)
        $process = New-Object System.Diagnostics.Process
        $process.StartInfo = New-Object System.Diagnostics.ProcessStartInfo
        $process.StartInfo.FileName = $Executable
        # Windows filenames cannot contain quotes, and both arguments are files
        # rather than trailing-backslash directory names.
        $process.StartInfo.Arguments = '--measure "' + $recordPath + '" "' + $image + '"'
        $process.StartInfo.WorkingDirectory = Split-Path -Parent $Executable
        $process.StartInfo.UseShellExecute = $false
        $process.StartInfo.CreateNoWindow = $true
        $start = [System.Diagnostics.Stopwatch]::GetTimestamp()
        if (-not $process.Start()) { throw "Could not start $Executable" }
        if (-not $process.WaitForExit(20000)) {
            $process.Kill()
            throw "Measurement timed out for $image"
        }
        $finished = [System.Diagnostics.Stopwatch]::GetTimestamp()
        $exitCode = $process.ExitCode
        $process.Dispose()
        if ($exitCode -ne 0) { throw "Viewer exited with $exitCode for $image" }
        if (-not (Test-Path -LiteralPath $recordPath)) { throw "Viewer did not write $recordPath" }
        $record = Get-Content -LiteralPath $recordPath -Raw | ConvertFrom-Json
        if (-not $record.ok) { throw "Image measurement failed: $($record.error)" }
        if ($record.qpc_frequency -ne [System.Diagnostics.Stopwatch]::Frequency) {
            throw 'Parent and child timers do not share the same QPC frequency.'
        }
        if ($record.first_frame_qpc -lt $start -or $record.first_image_qpc -lt $start -or $record.refined_qpc -lt $record.first_image_qpc) {
            throw 'Viewer returned inconsistent QPC timestamps.'
        }
        $sample = [pscustomobject]@{
            image = $image
            image_index = $imageIndex + 1
            round = $round
            warmup = ($round -eq 0)
            bytes = (Get-Item -LiteralPath $image).Length
            dimensions = $record.dimensions
            first_frame_ms = (Milliseconds $record.first_frame_qpc $start $record.qpc_frequency)
            first_image_ms = (Milliseconds $record.first_image_qpc $start $record.qpc_frequency)
            refined_ms = (Milliseconds $record.refined_qpc $start $record.qpc_frequency)
            process_exit_ms = (Milliseconds $finished $start $record.qpc_frequency)
            first_stage = $record.first_stage
            decode_ms = $record.decode_ms
            qpc_start = $start
            child_record = $recordPath
        }
        $samples += $sample
        Write-Output ("{0} run {1}: first image {2:N1} ms; refined {3:N1} ms" -f (Split-Path -Leaf $image), $round, $sample.first_image_ms, $sample.refined_ms)
    }
}
$summary = @($samples | Where-Object { -not $_.warmup } | Group-Object image | ForEach-Object {
    [pscustomobject]@{
        image = $_.Name
        dimensions = $_.Group[0].dimensions
        samples = $_.Count
        first_frame_median_ms = (Get-Median @($_.Group.first_frame_ms))
        first_image_median_ms = (Get-Median @($_.Group.first_image_ms))
        refined_median_ms = (Get-Median @($_.Group.refined_ms))
        first_image_min_ms = ($_.Group.first_image_ms | Measure-Object -Minimum).Minimum
        first_image_max_ms = ($_.Group.first_image_ms | Measure-Object -Maximum).Maximum
    }
})
$report = [pscustomobject]@{
    executable = $Executable
    executable_sha256 = (Get-FileHash -LiteralPath $Executable -Algorithm SHA256).Hash.ToLowerInvariant()
    cache = 'Warm OS file cache; one excluded warm-up per image; new process for every sample'
    method = 'Parent Windows QPC immediately before Process.Start to child framebuffer screenshot-completion event; includes event-loop/readback delay, not physical monitor latency'
    qpc_frequency = [System.Diagnostics.Stopwatch]::Frequency
    os = [Environment]::OSVersion.VersionString
    summary = $summary
    runs = $samples
}
$report | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath (Join-Path $OutputDirectory 'results.json') -Encoding UTF8
$lines = @(
    '# Rust viewer: process-to-render measurements',
    '',
    "$Runs measured launches per image, plus one excluded warm-up. Warm OS file cache. Each sample starts a new native GUI process.",
    '',
    'The timer starts in the parent before process creation. Image times end when eframe reports a completed framebuffer screenshot, including readback and event-loop delay. Physical monitor presentation latency is outside scope.',
    '',
    '| Image | Dimensions | First UI frame, median | First image, median | Refined image, median |',
    '| --- | --- | ---: | ---: | ---: |'
)
foreach ($row in $summary) {
    $lines += '| {0} | {1} {6} {2} | {3:N1} ms | {4:N1} ms | {5:N1} ms |' -f (Split-Path -Leaf $row.image), $row.dimensions[0], $row.dimensions[1], $row.first_frame_median_ms, $row.first_image_median_ms, $row.refined_median_ms, ([char]0x00D7)
}
$lines += @('', 'First image may be a thumbnail; refined image is the viewport preview. Full-resolution development and first launch after an OS reboot are separate measurements.', '', "Executable SHA-256: $($report.executable_sha256)")
$lines | Set-Content -LiteralPath (Join-Path $OutputDirectory 'results.md') -Encoding UTF8
Write-Output ("Results: " + (Join-Path $OutputDirectory 'results.md'))
