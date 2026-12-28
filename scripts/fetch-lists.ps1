# Списки блокировщика не храним в git: у них своя лицензия, и они часто меняются.
$data = Join-Path $PSScriptRoot '..\data'
New-Item -ItemType Directory -Force $data | Out-Null
foreach ($name in 'easylist.txt', 'easyprivacy.txt') {
    Invoke-WebRequest "https://easylist.to/easylist/$name" -OutFile (Join-Path $data $name)
}
