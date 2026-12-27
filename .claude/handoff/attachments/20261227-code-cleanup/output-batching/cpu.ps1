param([int]$App,[int]$Daemon)
$all = Get-CimInstance Win32_Process | Select-Object ProcessId,ParentProcessId,Name,CommandLine,KernelModeTime,UserModeTime
function Under([int]$root) { $ids = New-Object System.Collections.Generic.HashSet[int]; [void]$ids.Add($root); do { $n = $ids.Count; foreach ($p in $all) { if ($ids.Contains([int]$p.ParentProcessId) -and $p.ProcessId -ne 0) { [void]$ids.Add([int]$p.ProcessId) } } } while ($ids.Count -ne $n); ,$ids }
$s = @{ app=0.0; browser=0.0; renderer=0.0; gpu=0.0; other=0.0; daemon=0.0; console=0.0 }
$a = Under $App; $d = Under $Daemon
foreach ($p in $all) { $id=[int]$p.ProcessId; $ms = ([double]$p.KernelModeTime+[double]$p.UserModeTime)/10000
  if ($id -eq $App) { $s.app += $ms } elseif ($id -eq $Daemon) { $s.daemon += $ms }
  elseif ($a.Contains($id) -and -not $d.Contains($id)) { if ($p.CommandLine -match '--type=renderer') { $s.renderer += $ms } elseif ($p.CommandLine -match '--type=gpu') { $s.gpu += $ms } elseif ($p.CommandLine -match '--type=') { $s.other += $ms } else { $s.browser += $ms } }
  elseif ($d.Contains($id)) { $s.console += $ms } }
$s.load = (Get-CimInstance Win32_Processor | Measure-Object -Property LoadPercentage -Average).Average
$s | ConvertTo-Json -Compress
