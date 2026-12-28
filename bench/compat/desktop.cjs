// Minimal desktop host. No Node access in the renderer.
const {app,BrowserWindow}=require('electron');
app.dock?.hide();
app.setPath('userData',process.cwd());
let window;
app.whenReady().then(()=>{
  window=new BrowserWindow({width:1280,height:800,show:false,
    webPreferences:{contextIsolation:true,nodeIntegration:false,sandbox:true,backgroundThrottling:false}});
  window.loadURL('about:blank');
});
