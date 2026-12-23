; Lets other devices on the network reach Hamsaye. Without this rule Windows asks on first start.
!macro NSIS_HOOK_POSTINSTALL
  nsExec::Exec 'netsh advfirewall firewall delete rule name="Hamsaye"'
  nsExec::Exec 'netsh advfirewall firewall add rule name="Hamsaye" dir=in action=allow program="$INSTDIR\hamsaye.exe" enable=yes profile=any'
!macroend
!macro NSIS_HOOK_PREUNINSTALL
  nsExec::Exec 'netsh advfirewall firewall delete rule name="Hamsaye"'
!macroend
