//! Resolve listening ports to Windows processes before addressing a local server.
use serde_json::Value;
use std::{path::Path,process::Stdio};

#[derive(Debug)]
pub struct Ownership { pub router:bool, pub gateway:bool, pub conflict:Option<String>, pub metrics:bool, pub idle_sleep:bool, pub gateway_started_at:Option<String> }

pub fn inspect(root:&str)->Result<Ownership,String>{
 let net=crate::network_control::read(root)?;
 let (router,http,https)=net.as_ref().map(|n|(n.internal_port,n.http_port,n.https_port)).unwrap_or((11111,11111,11112));
 let active_ports=if net.as_ref().is_some_and(|n|!n.local_enabled&&!n.lan_enabled){router.to_string()}else{format!("{router},{http},{https}")};
 let script=r#"$ErrorActionPreference='Stop';[Console]::OutputEncoding=[System.Text.UTF8Encoding]::new($false)
$ports=@($env:NMS_PORTS.Split(',')|ForEach-Object {[int]$_})
$processById=@{}
$items=@(Get-NetTCPConnection -State Listen -ErrorAction Stop | Where-Object {$_.LocalPort -in $ports} | ForEach-Object {
 $processId=[int]$_.OwningProcess
 if (-not $processById.ContainsKey($processId)) {
  $processById[$processId]=Get-CimInstance Win32_Process -Filter ("ProcessId="+$processId) -ErrorAction SilentlyContinue
 }
 $p=$processById[$processId]
 @{port=[int]$_.LocalPort;pid=[int]$_.OwningProcess;name=if($p){$p.Name}else{'Unbekannt'};exe=if($p){$p.ExecutablePath}else{''};args=if($p){$p.CommandLine}else{''};started=if($p.CreationDate){$p.CreationDate.ToUniversalTime().ToString('o')}}
})
ConvertTo-Json -InputObject @($items) -Compress -Depth 3"#;
 let output=crate::background_command("powershell.exe").args(["-NoLogo","-NoProfile","-NonInteractive","-Command",script]).env("NMS_PORTS",active_ports).stdin(Stdio::null()).output().map_err(|_|"Portprüfung konnte nicht gestartet werden.")?;
 if !output.status.success(){return Err("Die Portbelegung konnte nicht zuverlässig geprüft werden.".into())}
 let list:Vec<Value>=serde_json::from_slice(&output.stdout).map_err(|_|"Die Portbelegung konnte nicht ausgewertet werden.")?;
 let root_path=dunce::canonicalize(root).unwrap_or_else(|_|Path::new(root).to_path_buf());let root=root_path.as_path();let router_pid=std::fs::read_to_string(root.join("config/router.pid")).ok().and_then(|s|s.trim().parse::<u64>().ok());
 let gateway_pid=std::fs::read_to_string(root.join("config/https-proxy.pid")).ok().and_then(|s|s.trim().parse::<u64>().ok());
 let norm=|p:&Path|p.to_string_lossy().replace('/',"\\").to_lowercase();
 let router_exe=norm(&root.join("bin/llama-server.exe"));let preset=norm(&root.join("config/models.ini"));let gateway=norm(&root.join(if net.is_some(){"network-gateway.cjs"}else{"https-proxy.js"}));
 let node=if root.join("runtime/node.exe").is_file()||root.join("config/managed-runtime").is_file(){norm(&root.join("runtime/node.exe"))}else{r"c:\program files\nodejs\node.exe".into()};
 let mut owned_router=false;let mut owned_gateway=false;let mut conflict=None;let mut metrics=false;let mut idle_sleep=false;let mut gateway_started_at=None;
 for item in list {let port=item["port"].as_u64().unwrap_or(0) as u16;let pid=item["pid"].as_u64();let exe=item["exe"].as_str().unwrap_or("").replace('/',"\\").to_lowercase();let args=item["args"].as_str().unwrap_or("").replace('/',"\\").to_lowercase();
  let is_router=port==router&&pid.is_some()&&pid==router_pid&&exe==router_exe&&args.contains("--models-preset")&&args.contains(&preset);
  let is_gateway=(port==https||(net.is_some()&&port==http))&&pid.is_some()&&pid==gateway_pid&&exe==node&&args.contains(&gateway);
  let managed=port==router&&net.is_some()&&pid.is_some()&&pid==gateway_pid&&exe==node&&args.contains(&gateway)&&args.split_whitespace().any(|v|v=="--gpu-supervisor");
  if managed || is_gateway {gateway_started_at=item["started"].as_str().map(str::to_owned);}
  if managed {owned_router=true;let behavior=crate::model_lifecycle::read(root)?;idle_sleep=behavior.idle_minutes>0;metrics=idle_sleep;}
  else if is_router{owned_router=true;let parts:Vec<_>=args.split_whitespace().collect();metrics=parts.contains(&"--metrics");idle_sleep=parts.windows(2).any(|w|w[0]=="--sleep-idle-seconds"&&w[1].parse::<i64>().is_ok_and(|v|v>0));}else if is_gateway{owned_gateway=true}else {let name=item["name"].as_str().unwrap_or("Unbekannt");conflict.get_or_insert_with(||format!("Port {port} ist durch {name} (PID {}) belegt und gehört nicht zu dieser Servereinrichtung.",pid.unwrap_or(0)));}
 }
 Ok(Ownership{router:owned_router,gateway:owned_gateway,conflict,metrics,idle_sleep,gateway_started_at})
}
pub async fn check(root:String)->Result<Ownership,String>{tauri::async_runtime::spawn_blocking(move||inspect(&root)).await.map_err(|_|"Portprüfung konnte nicht ausgeführt werden.".to_string())?}
pub async fn require_router(root:&str)->Result<(),String>{let s=check(root.to_owned()).await?;if let Some(e)=s.conflict{return Err(e)}if !s.router{return Err("Der Server dieser Einrichtung läuft nicht oder konnte nicht zugeordnet werden.".into())}Ok(())}

#[cfg(test)] mod tests{
 use super::*;
 #[test] #[ignore="opens an isolated local listener and checks Windows port ownership"] fn foreign_listener_is_reported_and_never_contacted(){
  use std::net::TcpListener;
  let listener=TcpListener::bind("127.0.0.1:0").unwrap();listener.set_nonblocking(true).unwrap();let port=listener.local_addr().unwrap().port();
  let unused=||{let s=TcpListener::bind("127.0.0.1:0").unwrap();s.local_addr().unwrap().port()};let http=unused();let https=unused();
  let base=Path::new(env!("CARGO_MANIFEST_DIR")).join("target");let root=base.join(format!("ownership-test-{}",std::process::id()));std::fs::create_dir(&root).unwrap();std::fs::create_dir(root.join("config")).unwrap();std::fs::write(root.join("launcher.ps1"),"# fixture").unwrap();
  std::fs::write(root.join("config/api-network.json"),serde_json::json!({"localEnabled":true,"lanEnabled":false,"lanAddress":"192.168.1.1","httpPort":http,"httpsPort":https,"internalPort":port}).to_string()).unwrap();
  let root_string=root.to_string_lossy().into_owned();
  tauri::async_runtime::block_on(async {let snapshot=crate::server_snapshot(root_string.clone()).await.unwrap();assert_eq!(snapshot["routerAvailable"],false);assert!(snapshot["profiles"].as_array().unwrap().is_empty());assert!(snapshot["portConflict"].as_str().unwrap().contains(&format!("Port {port}")));assert!(crate::model_action(root_string.clone(),"foreign".into(),"load".into(),None).await.unwrap_err().contains("belegt"));assert!(crate::server_action(root_string.clone(),"start".into()).await.unwrap_err().contains("belegt"));});
  assert_eq!(listener.accept().unwrap_err().kind(),std::io::ErrorKind::WouldBlock);
  std::fs::write(root.join("config/api-network.json"),serde_json::json!({"localEnabled":false,"lanEnabled":false,"lanAddress":"192.168.1.1","httpPort":port,"httpsPort":https,"internalPort":http}).to_string()).unwrap();assert!(inspect(&root_string).unwrap().conflict.is_none(),"disabled HTTP listener should not conflict");
  let base=dunce::canonicalize(base).unwrap();let actual=dunce::canonicalize(&root).unwrap();assert_eq!(actual.parent(),Some(base.as_path()));std::fs::remove_dir_all(root).unwrap();
 }
 #[test] #[ignore="starts an isolated llama.cpp router with an empty model list on a temporary port"]
 fn own_router_is_identified_and_another_setup_is_blocked(){
  use std::{fs,net::TcpListener,process::{Child,Stdio},time::Duration};
  struct Guard(Child);impl Drop for Guard{fn drop(&mut self){let _=self.0.kill();let _=self.0.wait();}}
  let sockets:Vec<_>=(0..3).map(|_|TcpListener::bind("127.0.0.1:0").unwrap()).collect();let ports:Vec<_>=sockets.iter().map(|s|s.local_addr().unwrap().port()).collect();drop(sockets);
  let base=Path::new(env!("CARGO_MANIFEST_DIR")).join("target");let dir=base.join(format!("ownership-router-{}",std::process::id()));fs::create_dir(&dir).unwrap();let a=dir.join("server-a");let b=dir.join("server-b");
  let bundled=Path::new(env!("CARGO_MANIFEST_DIR")).join("../installer/payload/bin");
  for root in [&a,&b]{fs::create_dir_all(root.join("config")).unwrap();fs::write(root.join("launcher.ps1"),"# fixture").unwrap();fs::write(root.join("config/models.ini"),"version = 1\n").unwrap();fs::write(root.join("config/api-network.json"),serde_json::json!({"localEnabled":true,"lanEnabled":false,"lanAddress":"192.168.1.1","httpPort":ports[1],"httpsPort":ports[2],"internalPort":ports[0]}).to_string()).unwrap();}
  fs::create_dir(a.join("bin")).unwrap();for entry in fs::read_dir(bundled).unwrap(){let e=entry.unwrap();if e.file_type().unwrap().is_file(){fs::hard_link(e.path(),a.join("bin").join(e.file_name())).unwrap()}}
  let exe=a.join("bin/llama-server.exe");let mut command=crate::background_command(&exe.to_string_lossy());command.args(["--host","127.0.0.1","--port",&ports[0].to_string(),"--models-preset"]).arg(a.join("config/models.ini")).args(["--models-max","1","--no-webui"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());let child=Guard(command.spawn().unwrap());fs::write(a.join("config/router.pid"),child.0.id().to_string()).unwrap();
  let client=crate::client().unwrap();tauri::async_runtime::block_on(async{let mut ready=false;for _ in 0..100{if crate::get_json(&client,&format!("http://127.0.0.1:{}/health",ports[0]),&None).await.is_ok(){ready=true;break}tokio::time::sleep(Duration::from_millis(100)).await}assert!(ready);let good=crate::server_snapshot(a.to_string_lossy().into_owned()).await.unwrap();assert_eq!(good["routerAvailable"],true);assert!(good["portConflict"].is_null());let foreign=crate::server_snapshot(b.to_string_lossy().into_owned()).await.unwrap();assert_eq!(foreign["routerAvailable"],false);assert!(foreign["portConflict"].as_str().unwrap().contains("belegt"));});drop(child);
  let base=dunce::canonicalize(base).unwrap();let actual=dunce::canonicalize(&dir).unwrap();assert_eq!(actual.parent(),Some(base.as_path()));fs::remove_dir_all(dir).unwrap();
 }
}
