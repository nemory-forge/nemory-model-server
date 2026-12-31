import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { GpuLiveOverview, GpuModePicker, GpuModeSettings, GpuOverview, type ActiveGpu, type GpuMode } from "./GpuSettings";

const nvidia = { backend:"cuda", id:"CUDA0", name:"GeForce" } as const;
const radeon = { backend:"vulkan", id:"Vulkan1", name:"Radeon" } as const;

afterEach(cleanup);

test("switches between available GPU modes with exactly one mode selected", () => {
  localStorage.clear();
  const onMode = vi.fn();
  const worker = { backend: "cuda", device: "CUDA0" } as const;
  const secondWorker = { backend: "vulkan", device: "Vulkan1" } as const;
  const picker = (active: GpuMode, multiple: boolean, sharedAvailable: boolean, busy = false) =>
    <GpuModePicker configuration={{ settings: { workers: multiple ? [worker, secondWorker] : [worker] },
      devices: [nvidia, radeon], errors: [], sharedAvailable }} active={active} busy={busy} onMode={onMode} />;
  const view = render(picker("single", false, false));
  const single = screen.getByRole("radio", { name: "Eine GPU" });
  const separate = screen.getByRole("radio", { name: "Je GPU ein Modell" });
  const shared = screen.getByRole("radio", { name: "Ein Modell auf mehreren GPUs" });
  expect(single).toHaveProperty("checked", true);
  expect(separate).toHaveProperty("disabled", true);
  expect(shared).toHaveProperty("disabled", true);
  fireEvent.click(single);
  expect(onMode).not.toHaveBeenCalled();
  view.rerender(picker("single", true, false));
  expect(separate).toHaveProperty("disabled", false);
  expect(shared).toHaveProperty("disabled", true);
  fireEvent.click(separate);
  expect(onMode).toHaveBeenLastCalledWith("separate");
  view.rerender(picker("single", true, true, true));
  expect(single).toHaveProperty("checked", true);
  expect(separate).toHaveProperty("disabled", true);
  view.rerender(picker("separate", true, true));
  expect(single).toHaveProperty("checked", false);
  expect(separate).toHaveProperty("checked", true);
  expect(shared).toHaveProperty("disabled", false);
});

test("saves the Radeon and NVIDIA as separate GPU choices",()=>{
  localStorage.clear();
  const save=vi.fn();
  render(<GpuModeSettings configuration={{settings:{workers:[]},devices:[nvidia,radeon],errors:[]}}
    busy={false} onRefresh={()=>{}} onSave={save}/>);
  fireEvent.change(screen.getByLabelText("GPU 1"),{target:{value:nvidia.id}});
  fireEvent.click(screen.getByRole("button",{name:"GPU hinzufügen"}));
  fireEvent.change(screen.getByLabelText("GPU 2"),{target:{value:radeon.id}});
  fireEvent.click(screen.getByRole("button",{name:"GPU-Auswahl übernehmen"}));
  expect(save).toHaveBeenCalledWith({mode:"separate",workers:[{backend:"cuda",device:"CUDA0"},{backend:"vulkan",device:"Vulkan1"}]});
});

test("allows five distinct cards and disables adding a sixth",()=>{
  const devices=Array.from({length:6},(_,index)=>({backend:"cuda" as const,id:"CUDA"+index,name:"GeForce"}));
  const save=vi.fn();
  render(<GpuModeSettings configuration={{settings:{workers:[]},devices,errors:[]}}
    busy={false} onRefresh={()=>{}} onSave={save}/>);
  const add=screen.getByRole("button",{name:"GPU hinzufügen"});
  for (let index=0;index<5;index++) {
    if(index)fireEvent.click(add);
    fireEvent.change(screen.getByLabelText("GPU "+(index+1)),{target:{value:devices[index].id}});
  }
  expect(add).toHaveProperty("disabled",true);
  fireEvent.click(screen.getByRole("button",{name:"GPU-Auswahl übernehmen"}));
  expect(save.mock.calls[0][0].workers).toHaveLength(5);
});

test("shows two simultaneously loaded profiles and unloads the selected GPU only",()=>{
  localStorage.clear();
  const action=vi.fn();
  const gpus: ActiveGpu[]=[
    {slot:1,backend:"cuda",device:"CUDA0",build:"b123"},
    {slot:2,backend:"vulkan",device:"Vulkan1",build:"b123"},
  ];
  render(<GpuOverview gpus={gpus} profiles={[
    {id:"nvidia-chat",state:"loaded",gpuSlot:1,loadedContext:4096,slotBusy:true},
    {id:"radeon-chat",state:"loaded",gpuSlot:2,loadedContext:1024,slotBusy:false},
  ]} adapters={[
    {name:"GeForce",vendor:0x10de,percent:65,dedicatedTotalBytes:16*1024**3,dedicatedUsedBytes:10*1024**3,sharedUsedBytes:0},
    {name:"Radeon",vendor:0x1002,percent:20,dedicatedTotalBytes:0,dedicatedUsedBytes:null,sharedUsedBytes:1024**3},
  ]} busy={false} onAction={action} status={state=>state}/>);
  const first = within(screen.getByRole("article",{name:"GPU 1 · GeForce"}));
  const second = within(screen.getByRole("article",{name:"GPU 2 · Radeon"}));
  expect(within(first.getByLabelText("Modell für GPU 1")).getByRole("option").textContent).toBe("nvidia-chat · llama.cpp");
  expect(within(second.getByLabelText("Modell für GPU 2")).getByRole("option").textContent).toBe("radeon-chat · llama.cpp");
  expect(first.getByText("65 %")).toBeTruthy();
  expect(first.getByText("10,0 / 16,0 GiB")).toBeTruthy();
  expect(first.getByText("Aktiv")).toBeTruthy();
  expect(second.getByText("20 %")).toBeTruthy();
  expect(second.getByText("1,0 GiB")).toBeTruthy();
  expect(second.getByText("Gemeinsamer RAM")).toBeTruthy();
  expect(second.getByText("Bereit")).toBeTruthy();
  fireEvent.click(second.getByRole("button",{name:"Von GPU 2 entladen"}));
  expect(action).toHaveBeenCalledExactlyOnceWith("radeon-chat","unload");
});

test("keeps telemetry and model selection together with a single GPU",()=>{
  localStorage.clear();
  const action=vi.fn();
  render(<GpuOverview gpus={[{slot:1,backend:"cuda",device:"CUDA0",build:"b123",name:"GeForce"}]}
    profiles={[
      {id:"first",runtime:"strata",state:"loaded",gpuSlot:1,loadedContext:4096,slotBusy:false},
      {id:"second",state:"unloaded",gpuSlot:1,loadedContext:null},
    ]} adapters={[
      {name:"GeForce",vendor:0x10de,percent:0,dedicatedTotalBytes:16*1024**3,dedicatedUsedBytes:8*1024**3,sharedUsedBytes:0},
    ]} busy={false} onAction={action} status={state=>state}/>);
  expect(screen.getAllByRole("article")).toHaveLength(1);
  const card = within(screen.getByRole("article",{name:"GPU 1 · GeForce"}));
  expect(card.getByText("0 %")).toBeTruthy();
  expect(card.getByText(/first · Strata · loaded/)).toBeTruthy();
  expect(card.getByRole("option",{name:"first · Strata"})).toBeTruthy();
  fireEvent.change(card.getByLabelText("Modell für GPU 1"),{target:{value:"second"}});
  fireEvent.click(card.getByRole("button",{name:"Auf GPU 1 laden"}));
  expect(action).toHaveBeenCalledExactlyOnceWith("second","load");
});

test("prevents loading an incomplete profile from the GPU overview",()=>{
  localStorage.clear();
  const action=vi.fn();
  render(<GpuOverview gpus={[{slot:1,backend:"cuda",device:"CUDA0",build:"b123"}]}
    profiles={[{id:"incomplete",state:"unloaded",gpuSlot:1,loadedContext:null,
      modelFileIssues:[{path:"D:/Models/part-2.gguf",blocking:true}]}]}
    adapters={[]} busy={false} onAction={action} status={state=>state}/>);
  const load=screen.getByRole("button",{name:"Auf GPU 1 laden"});
  expect(load).toHaveProperty("disabled",true);
  expect(screen.getByText("Modelldatei fehlt").getAttribute("title")).toBe("D:/Models/part-2.gguf");
  fireEvent.click(load);
  expect(action).not.toHaveBeenCalled();
});

test("shows live load, shared memory and token counts separately for each GPU",()=>{
  localStorage.clear();
  const gpus: ActiveGpu[]=[
    {slot:1,backend:"cuda",device:"CUDA0",build:"b123",name:"GeForce"},
    {slot:2,backend:"vulkan",device:"Vulkan1",build:"b123",name:"Radeon"},
  ];
  render(<GpuLiveOverview gpus={gpus} profiles={[
    {id:"nvidia-chat",state:"loaded",gpuSlot:1,loadedContext:4096,slotBusy:true},
    {id:"radeon-chat",state:"loaded",gpuSlot:2,loadedContext:1024,slotBusy:false},
  ]} adapters={[
    {name:"Other Radeon",vendor:0x1002,percent:50,dedicatedTotalBytes:0,dedicatedUsedBytes:null,sharedUsedBytes:null},
    {name:"Radeon",vendor:0x1002,percent:72,dedicatedTotalBytes:512*1024**2,dedicatedUsedBytes:256*1024**2,sharedUsedBytes:1024**3},
    {name:"GeForce",vendor:0x10de,percent:35,dedicatedTotalBytes:16*1024**3,dedicatedUsedBytes:8*1024**3,sharedUsedBytes:0},
  ]} events={[
    {state:"finished",model:"nvidia-chat",gpuSlot:1,gpuDevice:"CUDA0",inputTokens:11,outputTokens:4},
    {state:"finished",model:"radeon-chat",gpuSlot:2,gpuDevice:"Vulkan1",inputTokens:22,outputTokens:6},
    {state:"finished",model:"old-card",gpuSlot:1,gpuDevice:"CUDA1",inputTokens:99,outputTokens:99},
  ]}/>);
  expect(screen.getByText("Auslastung: 35 %")).toBeTruthy();
  expect(screen.getByText("Auslastung: 72 %")).toBeTruthy();
  expect(screen.getByText("Gemeinsam genutzter GPU-Speicher: 1,0 GiB")).toBeTruthy();
  expect(screen.getByText("11 Eingabe · 4 Ausgabe")).toBeTruthy();
  expect(screen.getByText("22 Eingabe · 6 Ausgabe")).toBeTruthy();
  expect(screen.queryByText("99 Eingabe · 99 Ausgabe")).toBeNull();
});
