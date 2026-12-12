import {afterEach,expect,it,vi} from "vitest";
import {act,cleanup,fireEvent,render,screen,waitFor,within} from "@testing-library/react";
import type {Channel} from "@tauri-apps/api/core";
import {InstallerWizard} from "./InstallerWizard";
const mocked=vi.hoisted(()=>({invoke:vi.fn(),close:vi.fn()}));
vi.mock("@tauri-apps/api/core",()=>({invoke:mocked.invoke,Channel:class {onmessage=()=>{}}}));
vi.mock("@tauri-apps/api/window",()=>({getCurrentWindow:()=>({close:mocked.close})}));
afterEach(()=>{cleanup();localStorage.clear();mocked.invoke.mockReset();mocked.close.mockReset()});
it("selects a destination without installing until requested",async()=>{
 mocked.invoke.mockImplementation(async(name:string)=>name==="installer_info"?{defaultDir:"C:\\Program Files\\Nemory Model Server",version:"0.1.0"}:name==="select_folder"?"E:\\Nemory Test":undefined);
 render(<InstallerWizard/>);await screen.findByDisplayValue("C:\\Program Files\\Nemory Model Server");fireEvent.click(screen.getByRole("button",{name:"Durchsuchen"}));await screen.findByDisplayValue("E:\\Nemory Test\\Nemory Model Server");expect(mocked.invoke).not.toHaveBeenCalledWith("installer_install",expect.anything());fireEvent.click(screen.getByRole("button",{name:"Installieren"}));await waitFor(()=>expect(mocked.invoke).toHaveBeenCalledWith("installer_install",{directory:"E:\\Nemory Test\\Nemory Model Server",language:"de",progress:expect.anything()}));expect(await screen.findByText("Installation abgeschlossen")).toBeTruthy();
});

it("offers an update for the registered destination and starts only on confirmation", async () => {
 const defaultDir="E:\\Nemory";
 mocked.invoke.mockImplementation(async (name: string) => name==="installer_info"
  ? { defaultDir, mode:"update", language:"en", installedVersion:"1.0.19", version:"1.0.20" }
  : undefined);
 render(<InstallerWizard/>);
 const button=await screen.findByRole("button",{name:"Update app"});
 expect(screen.getByText("Installed: 1.0.19 · Setup: 1.0.20")).toBeTruthy();
 expect(screen.getByDisplayValue(defaultDir)).toHaveProperty("readOnly",true);
 expect(screen.queryByRole("button",{name:"Browse"})).toBeNull();
 expect(mocked.invoke).not.toHaveBeenCalledWith("installer_update",expect.anything());
 fireEvent.click(button);
 expect(await screen.findByText("Version 1.0.20 installed")).toBeTruthy();
 expect(mocked.invoke).toHaveBeenCalledWith("installer_update",{progress:expect.anything()});
 expect(mocked.invoke).not.toHaveBeenCalledWith("installer_install",expect.anything());
});

it.each([
 ["1.0.20","Diese Version ist bereits installiert.","This version is already installed."],
 ["1.0.21","Die installierte Version ist neuer als dieses Setup.","The installed version is newer than this setup."],
])("blocks setup updates from installed version %s", async (installedVersion, updateBlocked, message) => {
 mocked.invoke.mockResolvedValue({
  defaultDir:"E:\\Nemory",mode:"update",language:"en",installedVersion,version:"1.0.20",updateBlocked,
 });
 render(<InstallerWizard/>);
 const button=await screen.findByRole("button",{name:"Update app"});
 expect(button).toHaveProperty("disabled",true);
 expect(screen.getByRole("status").textContent).toBe(message);
 fireEvent.click(button);
 expect(mocked.invoke).not.toHaveBeenCalledWith("installer_update",expect.anything());
});
it("keeps the selected path and displays an installation error",async()=>{
 mocked.invoke.mockImplementation(async(name:string)=>{if(name==="installer_info")return{defaultDir:"E:\\Already used",version:"0.1.0"};if(name==="installer_install")throw Error("Ordner ist nicht leer");return null});
 render(<InstallerWizard/>);await screen.findByDisplayValue("E:\\Already used");fireEvent.click(screen.getByRole("button",{name:"Installieren"}));expect((await screen.findByRole("alert")).textContent).toContain("Ordner ist nicht leer");expect(screen.getByDisplayValue("E:\\Already used")).toBeTruthy();
});
it("offers removal while explaining that user data stays",async()=>{
 mocked.invoke.mockImplementation(async(name:string)=>name==="installer_info"?{defaultDir:"E:\\Nemory",version:"0.1.0",mode:"uninstall"}:undefined);
 render(<InstallerWizard/>);expect(await screen.findByText("Nemory Model Server entfernen")).toBeTruthy();expect(screen.getByText(/Modelle, Serverdaten, Zertifikate und Einstellungen bleiben erhalten/)).toBeTruthy();fireEvent.click(screen.getByRole("button",{name:"Deinstallieren"}));await waitFor(()=>expect(mocked.invoke).toHaveBeenCalledWith("installer_uninstall",{removeServer:false,removeModels:false,progress:expect.anything()}));expect(await screen.findByText("Deinstallation abgeschlossen")).toBeTruthy();
});

it("previews actual locations and requires explicit confirmation before removing data",async()=>{
 const locations={serverRoots:["D:\\NMS-Fixture\\Server"],modelRoots:["D:\\NMS-Fixture\\Models"],profileFiles:["D:\\NMS-Fixture\\Models\\model.gguf"]};
 mocked.invoke.mockImplementation(async(name:string)=>name==="installer_info"?{defaultDir:"E:\\Nemory",version:"0.1.0",mode:"uninstall",dataLocations:locations}:name==="prepare_uninstall_data"?{...locations,serverFiles:3,modelFiles:1,appDataRoot:null,appDataFiles:0}:[]);
 render(<InstallerWizard/>);const checkbox=await screen.findByRole("checkbox",{name:"Serverdaten entfernen"});expect((checkbox as HTMLInputElement).checked).toBe(false);fireEvent.click(checkbox);await screen.findByText(/Serverdateien: 3/);fireEvent.click(screen.getByRole("checkbox",{name:"Modelle entfernen"}));
 expect(await screen.findByText(/Serverdateien: 3/)).toBeTruthy();expect(screen.getByText(/Modelle: D:/)).toBeTruthy();fireEvent.click(screen.getByRole("button",{name:"Deinstallieren"}));expect(await screen.findByRole("dialog",{name:"Daten endgültig entfernen?"})).toBeTruthy();expect(mocked.invoke).not.toHaveBeenCalledWith("installer_uninstall",expect.anything());fireEvent.click(within(screen.getByRole("dialog",{name:"Daten endgültig entfernen?"})).getByRole("button",{name:"Abbrechen"}));fireEvent.click(screen.getByRole("button",{name:"Deinstallieren"}));fireEvent.click(screen.getByRole("button",{name:"Endgültig entfernen"}));await waitFor(()=>expect(mocked.invoke).toHaveBeenCalledWith("installer_uninstall",{removeServer:true,removeModels:true,progress:expect.anything()}));
});
it("does not offer complete removal when locations are unknown",async()=>{
 mocked.invoke.mockImplementation(async(name:string)=>name==="installer_info"?{defaultDir:"E:\\Nemory",version:"0.1.0",mode:"uninstall",dataLocations:null,dataLocationsError:"Unbekannt"}:null);
 render(<InstallerWizard/>);expect(await screen.findByText(/Speicherorte nicht verfügbar/)).toBeTruthy();expect(screen.getByRole("checkbox",{name:"Serverdaten entfernen"})).toHaveProperty("disabled",true);
});

it.each([[true,false],[false,true],[true,true]])("passes independent removal choices %s %s",async(server,models)=>{
 const locations={serverRoots:["D:\\NMS-Fixture\\Server"],modelRoots:["D:\\NMS-Fixture\\Models"],profileFiles:[]};
 mocked.invoke.mockImplementation(async(name:string)=>name==="installer_info"?{defaultDir:"E:\\Nemory",version:"0.1.0",mode:"uninstall",dataLocations:locations}:name==="prepare_uninstall_data"?{...locations,serverFiles:1,modelFiles:1,appDataRoot:null,appDataFiles:0}:[]);
 render(<InstallerWizard/>);await screen.findByRole("checkbox",{name:"Serverdaten entfernen"});
 if(server){fireEvent.click(screen.getByRole("checkbox",{name:"Serverdaten entfernen"}));await screen.findByText(/Serverdateien: 1/)}
 if(models){fireEvent.click(screen.getByRole("checkbox",{name:"Modelle entfernen"}));await screen.findByText(/Modelldateien und Zusätze: 1/)}
 fireEvent.click(screen.getByRole("button",{name:"Deinstallieren"}));fireEvent.click(screen.getByRole("button",{name:"Endgültig entfernen"}));
 await waitFor(()=>expect(mocked.invoke).toHaveBeenCalledWith("installer_uninstall",{removeServer:server,removeModels:models,progress:expect.anything()}));
});

it.each([
 {mode:"install",button:"Installieren",status:"Setup-Paket wird geprüft …",phase:"verifying",count:2*1048576,total:4*1048576,text:"2 / 4 MiB",done:"Installation abgeschlossen"},
 {mode:"uninstall",button:"Deinstallieren",status:"Programmdateien werden bearbeitet …",phase:"removingProgram",count:6,total:12,text:"6 von 12 Dateien",done:"Deinstallation abgeschlossen"},
])("renders real counters and a separate pending state for $mode",async(item)=>{
 let channel:Channel<{phase:string;completed:number|null;total:number|null}>|undefined;
 let finish:()=>void=()=>{};
 mocked.invoke.mockImplementation((name:string,args?:{progress:typeof channel})=>{
  if(name==="installer_info")return Promise.resolve({defaultDir:"E:\\Nemory",version:"1.0.19",mode:item.mode});
  channel=args?.progress;
  return new Promise<void>(resolve=>{finish=resolve});
 });
 render(<InstallerWizard/>);
 await screen.findByDisplayValue("E:\\Nemory");
 fireEvent.click(screen.getByRole("button",{name:item.button}));
 expect(screen.getByRole("progressbar",{name:"Vorgang wird vorbereitet …"}).tagName).toBe("DIV");
 act(()=>channel?.onmessage({phase:item.phase,completed:item.count,total:item.total}));
 const bar=screen.getByRole("progressbar",{name:item.status});
 expect(bar).toHaveProperty("value",item.count);
 expect(bar).toHaveProperty("max",item.total);
 expect(screen.getByText(item.text)).toBeTruthy();
 finish();
 expect(await screen.findByText(item.done)).toBeTruthy();
 expect(screen.queryByRole("progressbar")).toBeNull();
});

it("changes setup language and translates backend validation failures", async()=>{
 const invalid="Bitte einen gültigen absoluten Installationsordner wählen.";
 mocked.invoke.mockImplementation(async(name:string)=>{
  if(name==="installer_info")return {defaultDir:"C:\\Program Files\\Nemory Model Server",version:"0.1.6",language:"de"};
  if(name==="installer_install")throw invalid;
  return null;
 });
 render(<InstallerWizard/>);
 await screen.findByRole("heading",{name:"Nemory Model Server einrichten"});
 fireEvent.change(screen.getByRole("combobox",{name:"Sprache"}),{target:{value:"en"}});
 expect(screen.getByRole("heading",{name:"Set up Nemory Model Server"})).toBeTruthy();
 fireEvent.click(screen.getByRole("button",{name:"Install"}));
 expect((await screen.findByRole("alert")).textContent).toBe("Choose a valid absolute installation path.");
 fireEvent.change(screen.getByRole("combobox",{name:"Language"}),{target:{value:"de"}});
 expect(screen.getByRole("alert").textContent).toBe(invalid);
});

it("uses the recorded English language when uninstalling", async()=>{
 mocked.invoke.mockImplementation(async(name:string)=>name==="installer_info"
  ? {defaultDir:"E:\\Nemory",version:"0.1.6",mode:"uninstall",language:"en"}
  : []);
 render(<InstallerWizard/>);
 expect(await screen.findByRole("heading",{name:"Uninstall Nemory Model Server"})).toBeTruthy();
 fireEvent.click(screen.getByRole("button",{name:"Uninstall"}));
 expect(await screen.findByText("Uninstallation complete")).toBeTruthy();
 fireEvent.click(screen.getByRole("button",{name:"Close"}));
 expect(mocked.close).toHaveBeenCalledOnce();
});

it("keeps path and Windows error code when translating a setup error", async()=>{
 mocked.invoke.mockImplementation(async(name:string)=>{
  if(name==="installer_info")return {defaultDir:"E:\\Nemory",version:"0.1.6",language:"en"};
  if(name==="installer_install")throw "Zielordner kann nicht geöffnet werden: Zugriff verweigert (os error 5)";
 });
 render(<InstallerWizard/>);
 fireEvent.click(await screen.findByRole("button",{name:"Install"}));
 expect((await screen.findByRole("alert")).textContent).toContain("Windows denied access. Check the folder permissions. (Windows 5)");
 expect(screen.getByDisplayValue("E:\\Nemory")).toBeTruthy();
});
