$ErrorActionPreference = 'Stop'
$title = 'Nemory Model Server'
$english = $env:NMS_REOPEN_LANGUAGE -eq 'en'
$installing = if ($english) { 'Installing update …' } else { 'Update wird installiert …' }
$failed = if ($english) { 'The update failed. The app will reopen.' } else { 'Das Update ist fehlgeschlagen. Die App wird wieder geöffnet.' }
$recovery = if ($english) { 'Windows needs a restart to recover the app installation.' } else { 'Starte Windows neu, damit die App-Installation wiederhergestellt werden kann.' }
$unknown = if ($english) { 'The update result could not be confirmed.' } else { 'Das Ergebnis der Installation konnte nicht bestätigt werden.' }
$registry = [Microsoft.Win32.RegistryKey]::OpenBaseKey('LocalMachine', 'Registry64')
$entry = $registry.OpenSubKey($env:NMS_REOPEN_REG)
$deadline = [DateTime]::UtcNow.AddMinutes(12)
$id = $env:NMS_REOPEN_ID
$script:outcome = 'unknown'

function Read-Outcome {
    $value = $entry.GetValue('NmsUpdateResult')
    if ($value -eq "${id}:ok") { return 'ok' }
    if ($value -eq "${id}:failed") { return 'failed' }
    if ($value -eq "${id}:recovery") { return 'recovery' }
    if ([DateTime]::UtcNow -ge $deadline) { return 'unknown' }
    return 'pending'
}

try {
    Add-Type -AssemblyName System.Windows.Forms
    Add-Type -AssemblyName System.Drawing
    [System.Windows.Forms.Application]::EnableVisualStyles()
    $form = New-Object Windows.Forms.Form
    $form.Text = $title
    $form.ClientSize = [Drawing.Size]::new(396, 112)
    $form.StartPosition = 'CenterScreen'
    $form.FormBorderStyle = 'FixedDialog'
    $form.ControlBox = $false
    $form.BackColor = [Drawing.Color]::FromArgb(25, 25, 25)
    $form.ForeColor = [Drawing.Color]::White
    $form.Font = [Drawing.Font]::new('Segoe UI', 10)
    $label = New-Object Windows.Forms.Label
    $label.Text = $installing
    $label.AutoSize = $true
    $label.Location = [Drawing.Point]::new(24, 24)
    $form.Controls.Add($label)
    $bar = New-Object Windows.Forms.ProgressBar
    $bar.Location = [Drawing.Point]::new(24, 59)
    $bar.Size = [Drawing.Size]::new(348, 9)
    $bar.Style = 'Marquee'
    $bar.MarqueeAnimationSpeed = 35
    $form.Controls.Add($bar)
    $timer = New-Object Windows.Forms.Timer
    $timer.Interval = 350
    $timer.Add_Tick({
        try { $outcome = Read-Outcome } catch { $outcome = 'unknown' }
        if ($outcome -ne 'pending') {
            $script:outcome = $outcome
            $timer.Stop()
            $form.Close()
        }
    })
    try {
        $timer.Start()
        [void]$form.ShowDialog()
    } finally {
        $timer.Dispose()
        $form.Dispose()
    }
} catch {
    # Keep the original reopen behavior if the status window cannot be created.
    do {
        $script:outcome = Read-Outcome
        if ($script:outcome -eq 'pending') { Start-Sleep -Milliseconds 500 }
    } while ($script:outcome -eq 'pending')
}

$notice = switch ($script:outcome) {
    'failed' { $failed }
    'recovery' { $recovery }
    'unknown' { $unknown }
}
if ($notice -and ('System.Windows.Forms.MessageBox' -as [type])) {
    [void][Windows.Forms.MessageBox]::Show($notice, $title)
}
if ($script:outcome -in @('ok', 'failed')) {
    Start-Process -FilePath $env:NMS_REOPEN_EXE -WorkingDirectory ([Environment]::SystemDirectory)
}
