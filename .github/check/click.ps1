param([int]$Id, [string]$Name, [switch]$Right, [string]$Pick = 'top')
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class M { [DllImport("user32.dll")] public static extern bool SetProcessDPIAware(); [DllImport("user32.dll")] public static extern bool SetCursorPos(int x,int y); [DllImport("user32.dll")] public static extern void mouse_event(uint f,uint x,uint y,uint d,IntPtr e); }
'@
[M]::SetProcessDPIAware() | Out-Null
$w = [Windows.Automation.AutomationElement]::FromHandle((Get-Process -Id $Id).MainWindowHandle)
$all = @($w.FindAll('Descendants', [Windows.Automation.Condition]::TrueCondition) | Where-Object { $_.Current.Name -like $Name -and -not $_.Current.BoundingRectangle.IsEmpty })
if (-not $all.Count) { "MISSING $Name"; $w.FindAll('Descendants', [Windows.Automation.Condition]::TrueCondition) | ForEach-Object { $_.Current.Name } | Where-Object { $_ } | Select-Object -First 60; exit }
$e = $all | Sort-Object { $_.Current.BoundingRectangle.Top } | Select-Object -First 1
$r = $e.Current.BoundingRectangle; $x = [int]($r.Left + $r.Width/2); $y = [int]($r.Top + $r.Height/2)
[M]::SetCursorPos($x, $y) | Out-Null; Start-Sleep -m 400
if ($Right) { $d, $u = 8, 16 } else { $d, $u = 2, 4 }
[M]::mouse_event($d,0,0,0,[IntPtr]::Zero); Start-Sleep -m 80; [M]::mouse_event($u,0,0,0,[IntPtr]::Zero)
"clicked $Name at $x,$y"
