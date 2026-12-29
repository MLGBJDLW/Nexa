# Render fixed Mandarin text into memory. No playback, recording or disk PCM.
param([switch]$Stress)
$ErrorActionPreference='Stop'
$voice=New-Object -ComObject SAPI.SpVoice
$voice.Voice=$voice.GetVoices('Language=804').Item(0)
$prompts=[ordered]@{
    sum='一加一等于几'
    sum2='二加二等于几'
    difference='十一减九等于多少'
    clock='现在几点了'
    weekday='今天星期几'
    date='今天几号'
    check='能听到我说话吗'
    stop='停止'
    halt='请先停止'
    calendar='打开日历'
}
if ($Stress) {
    $prompts += [ordered]@{
        bilingual='切换到 Chrome 浏览器'
        mixed='在 Excel 里面打开表格'
        name='打开高德地图'
        product='打开腾讯会议'
        long='请把左边的标题改成星期五的会议安排先不要发送'
        constraint='只看一下当前窗口告诉我搜索框在哪里不要点击'
        bystander='小王帮我打开日历'
        reported='录音里说点击确认'
        steer='不对改点搜索框'
    }
}
$data=[ordered]@{}
foreach ($id in $prompts.Keys) {
    $memory=New-Object -ComObject SAPI.SpMemoryStream
    $format=New-Object -ComObject SAPI.SpAudioFormat
    $format.Type=18
    $memory.Format=$format
    $voice.AudioOutputStream=$memory
    $null=$voice.Speak($prompts[$id],0)
    if ($memory.Format.GetWaveFormatEx().SamplesPerSec -ne 16000) { throw 'Expected 16 kHz SAPI output.' }
    $data[$id]=[Convert]::ToBase64String([byte[]]$memory.GetData())
}
$data | ConvertTo-Json -Depth 2 -Compress
