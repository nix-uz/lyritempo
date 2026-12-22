$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
Add-Type -AssemblyName System.Runtime.WindowsRuntime
$managerType = [Windows.Media.Control.GlobalSystemMediaTransportControlsSessionManager, Windows.Media.Control, ContentType=WindowsRuntime]
$mediaType = [Windows.Media.Control.GlobalSystemMediaTransportControlsSessionMediaProperties, Windows.Media.Control, ContentType=WindowsRuntime]
$asTask = [System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {
    $_.Name -eq 'AsTask' -and $_.IsGenericMethod -and $_.GetParameters().Count -eq 1 -and
    $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1'
} | Select-Object -First 1
function Get-WinRTResult($operation, $resultType) {
    $task = $asTask.MakeGenericMethod($resultType).Invoke($null, @($operation))
    if (!$task.Wait(2500)) { throw 'Media session request timed out' }
    $task.Result
}
$manager = Get-WinRTResult ($managerType::RequestAsync()) $managerType
# One response per request. EOF on the parent pipe also stops the helper.
while ($null -ne [Console]::ReadLine()) {
    $players = @(foreach ($session in $manager.GetSessions()) {
        try {
            $info = $session.GetPlaybackInfo()
            $status = $info.PlaybackStatus.ToString()
            if ($status -notin 'Playing','Paused') { continue }
            $media = Get-WinRTResult ($session.TryGetMediaPropertiesAsync()) $mediaType
            $timeline = $session.GetTimelineProperties()
            $rate = $info.PlaybackRate
            if (!$rate -or $rate -le 0) { $rate = 1.0 }
            $position = $null
            $duration = $null
            if ($timeline) {
                $duration = ($timeline.EndTime - $timeline.StartTime).TotalSeconds
                $position = ($timeline.Position - $timeline.StartTime).TotalSeconds
                $age = ([DateTimeOffset]::UtcNow - [DateTimeOffset]$timeline.LastUpdatedTime).TotalSeconds
                if ($status -eq 'Playing' -and $age -gt 0 -and $age -lt 86400) {
                    $position += $age * $rate
                }
            }
            [pscustomobject]@{
                id = $session.SourceAppUserModelId
                title = $media.Title
                artist = if ($media.Artist) { $media.Artist } else { $media.AlbumArtist }
                album = $media.AlbumTitle
                playing = ($status -eq 'Playing')
                rate = $rate
                duration = $duration
                position = $position
            }
        } catch { continue } # A disappearing player must not hide other sessions.
    })
    [Console]::WriteLine((ConvertTo-Json -InputObject $players -Compress))
}
