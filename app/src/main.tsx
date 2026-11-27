import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { InstallerWizard } from "./InstallerWizard";

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    {getCurrentWindow().label === "installer" ? <InstallerWizard /> : <App />}
  </React.StrictMode>,
);
