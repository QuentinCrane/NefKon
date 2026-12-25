# The input method can create a second visible, untitled window in our process.
# Only target the primary NefKon workspace, never an IME overlay or another app.
if(!('NefKonTrialWindow' -as [type])){
Add-Type @'
using System;
using System.Diagnostics;
using System.Text;
using System.Runtime.InteropServices;
public static class NefKonTrialWindow {
    delegate bool Callback(IntPtr window, IntPtr param);
    [DllImport("user32.dll")] static extern bool EnumThreadWindows(int threadId, Callback callback, IntPtr param);
    [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr window,StringBuilder text,int count);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window,out uint pid);
    [DllImport("user32.dll")] static extern bool PostMessage(IntPtr window,int message,IntPtr w,IntPtr l);
    static bool Matches(IntPtr window,int pid){
        uint owner;
        if(window==IntPtr.Zero || GetWindowThreadProcessId(window,out owner)==0 || owner!=pid)return false;
        var text=new StringBuilder(256);
        return GetWindowText(window,text,256)>0 && text.ToString()=="NefKon   /   影像工作区";
    }
    public static IntPtr Find(Process process){
        process.Refresh();
        if(process.HasExited)return IntPtr.Zero;
        var window=process.MainWindowHandle;
        if(Matches(window,process.Id))return window;
        IntPtr found=IntPtr.Zero;
        foreach(ProcessThread thread in process.Threads){
            EnumThreadWindows(thread.Id,(h,p)=>{
                if(!Matches(h,process.Id))return true;
                found=h;
                return false;
            },IntPtr.Zero);
            if(found!=IntPtr.Zero)break;
        }
        return found;
    }
    [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr window,StringBuilder name,int count);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
    public static bool CancelPrintDialog(Process process){
        process.Refresh();
        if(process.HasExited)return false;
        bool closed=false;
        foreach(ProcessThread thread in process.Threads){
            EnumThreadWindows(thread.Id,(h,p)=>{
                var caption=new StringBuilder(128);
                var kind=new StringBuilder(128);
                uint owner;
                if(GetWindowThreadProcessId(h,out owner)==0 || owner!=process.Id || !IsWindowVisible(h))return true;
                if(GetClassName(h,kind,128)==0 || kind.ToString()!="#32770")return true;
                if(GetWindowText(h,caption,128)==0 || (caption.ToString()!="打印" && caption.ToString()!="Print"))return true;
                // WM_CLOSE dismisses the test dialog without accepting the selected printer.
                closed=PostMessage(h,16,IntPtr.Zero,IntPtr.Zero);
                return !closed;
            },IntPtr.Zero);
            if(closed)break;
        }
        return closed;
    }
    public static bool Close(Process process){
        var h=Find(process);
        return Matches(h,process.Id) && PostMessage(h,16,IntPtr.Zero,IntPtr.Zero);
    }
}
'@
}
