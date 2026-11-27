import {afterEach,expect,it,vi} from "vitest";
import {cleanup,fireEvent,render,screen,waitFor,within} from "@testing-library/react";
import {InstallerWizard} from "./InstallerWizard";
const mocked=vi.hoisted(()=>({invoke:vi.fn(),close:vi.fn()}));
vi.mock("@tauri-apps/api/core",()=>({invoke:mocked.invoke}));
vi.mock("@tauri-apps/api/window",()=>({getCurrentWindow:()=>({close:mocked.close})}));
afterEach(()=>{cleanup();localStorage.clear();mocked.invoke.mockReset();mocked.close.mockReset()});
it("selects a destination without installing until requested",async()=>{
 mocked.invoke.mockImplementation(async(name:string)=>name==="installer_info"?{defaultDir:"C:\\Program Files\\Nemory Model Server",version:"0.1.0"}:name==="select_folder"?"E:\\Nemory Test":undefined);
 render(<InstallerWizard/>);await screen.findByDisplayValue("C:\\Program Files\\Nemory Model Server");fireEvent.click(screen.getByRole("button",{name:"Durchsuchen"}));await screen.findByDisplayValue("E:\\Nemory Test\\Nemory Model Server");expect(mocked.invoke).not.toHaveBeenCalledWith("installer_install",expect.anything());fireEvent.click(screen.getByRole("button",{name:"Installieren"}));await waitFor(()=>expect(mocked.invoke).toHaveBeenCalledWith("installer_install",{directory:"E:\\Nemory Test\\Nemory Model Server",language:"de"}));expect(await screen.findByText("Installation abgeschlossen")).toBeTruthy();
});
it("keeps the selected path and displays an installation error",async()=>{
 mocked.invoke.mockImplementation(async(name:string)=>{if(name==="installer_info")return{defaultDir:"E:\\Already used",version:"0.1.0"};if(name==="installer_install")throw Error("Ordner ist nicht leer");return null});
 render(<InstallerWizard/>);await screen.findByDisplayValue("E:\\Already used");fireEvent.click(screen.getByRole("button",{name:"Installieren"}));expect((await screen.findByRole("alert")).textContent).toContain("Ordner ist nicht leer");expect(screen.getByDisplayValue("E:\\Already used")).toBeTruthy();
});
it("offers removal while explaining that user data stays",async()=>{
 mocked.invoke.mockImplementation(async(name:string)=>name==="installer_info"?{defaultDir:"E:\\Nemory",version:"0.1.0",mode:"uninstall"}:undefined);
 render(<InstallerWizard/>);expect(await screen.findByText("Nemory Model Server entfernen")).toBeTruthy();expect(screen.getByText(/Modelle, Serverdaten, Zertifikate und Einstellungen bleiben erhalten/)).toBeTruthy();fireEvent.click(screen.getByRole("button",{name:"Deinstallieren"}));await waitFor(()=>expect(mocked.invoke).toHaveBeenCalledWith("installer_uninstall",{removeServer:false,removeModels:false}));expect(await screen.findByText("Deinstallation abgeschlossen")).toBeTruthy();
});

it("previews actual locations and requires explicit confirmation before removing data",async()=>{
 const locations={serverRoots:["D:\\AI\\Server"],modelRoots:["D:\\AI\\Models"],profileFiles:["D:\\AI\\Models\\model.gguf"]};
 mocked.invoke.mockImplementation(async(name:string)=>name==="installer_info"?{defaultDir:"E:\\Nemory",version:"0.1.0",mode:"uninstall",dataLocations:locations}:name==="prepare_uninstall_data"?{...locations,serverFiles:3,modelFiles:1,appDataRoot:null,appDataFiles:0}:[]);
 render(<InstallerWizard/>);const checkbox=await screen.findByRole("checkbox",{name:"Serverdaten entfernen"});expect((checkbox as HTMLInputElement).checked).toBe(false);fireEvent.click(checkbox);await screen.findByText(/Serverdateien: 3/);fireEvent.click(screen.getByRole("checkbox",{name:"Modelle entfernen"}));
 expect(await screen.findByText(/Serverdateien: 3/)).toBeTruthy();expect(screen.getByText(/Modelle: D:/)).toBeTruthy();fireEvent.click(screen.getByRole("button",{name:"Deinstallieren"}));expect(await screen.findByRole("dialog",{name:"Daten endgültig entfernen?"})).toBeTruthy();expect(mocked.invoke).not.toHaveBeenCalledWith("installer_uninstall",expect.anything());fireEvent.click(within(screen.getByRole("dialog",{name:"Daten endgültig entfernen?"})).getByRole("button",{name:"Abbrechen"}));fireEvent.click(screen.getByRole("button",{name:"Deinstallieren"}));fireEvent.click(screen.getByRole("button",{name:"Endgültig entfernen"}));await waitFor(()=>expect(mocked.invoke).toHaveBeenCalledWith("installer_uninstall",{removeServer:true,removeModels:true}));
});
it("does not offer complete removal when locations are unknown",async()=>{
 mocked.invoke.mockImplementation(async(name:string)=>name==="installer_info"?{defaultDir:"E:\\Nemory",version:"0.1.0",mode:"uninstall",dataLocations:null,dataLocationsError:"Unbekannt"}:null);
 render(<InstallerWizard/>);expect(await screen.findByText(/Speicherorte nicht verfügbar/)).toBeTruthy();expect(screen.getByRole("checkbox",{name:"Serverdaten entfernen"})).toHaveProperty("disabled",true);
});

it.each([[true,false],[false,true],[true,true]])("passes independent removal choices %s %s",async(server,models)=>{
 const locations={serverRoots:["D:\\AI\\Server"],modelRoots:["D:\\AI\\Models"],profileFiles:[]};
 mocked.invoke.mockImplementation(async(name:string)=>name==="installer_info"?{defaultDir:"E:\\Nemory",version:"0.1.0",mode:"uninstall",dataLocations:locations}:name==="prepare_uninstall_data"?{...locations,serverFiles:1,modelFiles:1,appDataRoot:null,appDataFiles:0}:[]);
 render(<InstallerWizard/>);await screen.findByRole("checkbox",{name:"Serverdaten entfernen"});
 if(server){fireEvent.click(screen.getByRole("checkbox",{name:"Serverdaten entfernen"}));await screen.findByText(/Serverdateien: 1/)}
 if(models){fireEvent.click(screen.getByRole("checkbox",{name:"Modelle entfernen"}));await screen.findByText(/Modelldateien und Zusätze: 1/)}
 fireEvent.click(screen.getByRole("button",{name:"Deinstallieren"}));fireEvent.click(screen.getByRole("button",{name:"Endgültig entfernen"}));
 await waitFor(()=>expect(mocked.invoke).toHaveBeenCalledWith("installer_uninstall",{removeServer:server,removeModels:models}));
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
