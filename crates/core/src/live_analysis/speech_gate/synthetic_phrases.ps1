# Windows-only, explicitly invoked offline test. Do not access an audio device.
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Speech
$voice = New-Object System.Speech.Synthesis.SpeechSynthesizer
$voice.SetOutputToNull()
try {
    $voices = $voice.GetInstalledVoices()
    $cases = @('停','停止','等一下','先别动','不对，是右边那个','改成第二个','打开之前那个页面','先看看任务栏','Nexa，停止','Stop','No, the one on the right',
        '等会儿','等等','别点','停下','不对','取消','不要动','小助理暂停','改成左边吧','Stop now','Cancel','Pause','Hold on','That one')
    foreach ($rate in 16000,24000) {
        $format = [System.Speech.AudioFormat.SpeechAudioFormatInfo]::new(
            $rate,[System.Speech.AudioFormat.AudioBitsPerSample]::Sixteen,[System.Speech.AudioFormat.AudioChannel]::Mono)
        for ($id=0; $id -lt $cases.Length; $id++) {
            $locale = if ($id -in 9,10 -or $id -ge 20) { 'en-US' } else { 'zh-CN' }
            $item = $voices | Where-Object { $_.Enabled -and $_.VoiceInfo.Culture.Name -eq $locale } | Select-Object -First 1
            if (!$item) {throw "This offline test needs a $locale Windows speech voice."}
            $voice.SelectVoice($item.VoiceInfo.Name)
            $voice.Rate = if ($id -lt 11) { 0 } elseif ($id % 2 -eq 1) { 1 } else { -1 }
            $voice.SetOutputToWaveFile((Join-Path $env:NEXA_SPEECH_FIXTURE "$rate-$id.wav"),$format)
            $voice.Speak($cases[$id])
            $voice.SetOutputToNull()
        }
    }
} finally { $voice.Dispose() }
