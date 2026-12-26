Add-Type @"
using System;
using System.Runtime.InteropServices;
using System.Text;
public class SatelliteTest {
 delegate bool EnumProc(IntPtr h,IntPtr l);
 [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc cb,IntPtr l);
 [DllImport("user32.dll")] static extern int GetWindowText(IntPtr h,StringBuilder b,int len);
 [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h,out uint pid);
 [DllImport("user32.dll")] static extern IntPtr MonitorFromWindow(IntPtr h,uint flags);
 [StructLayout(LayoutKind.Sequential)] public struct Rect{public int L,T,R,B;}
 [StructLayout(LayoutKind.Sequential,CharSet=CharSet.Unicode)] struct Mon{public int size;public Rect monitor,work;public uint flags;[MarshalAs(UnmanagedType.ByValTStr,SizeConst=32)]public string device;}
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern bool GetMonitorInfo(IntPtr h,ref Mon m);
 [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h,out Rect r);
 [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h,IntPtr dc,uint flags);
 [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h,uint msg,IntPtr wp,IntPtr lp);
 public static string Dump(int pid){
  var result=new StringBuilder();EnumWindows(delegate(IntPtr h,IntPtr l){uint p;GetWindowThreadProcessId(h,out p);if(p==pid){var b=new StringBuilder(256);GetWindowText(h,b,b.Capacity);result.AppendLine(h.ToString()+" "+b.ToString());}return true;},IntPtr.Zero);return result.ToString();
 }
 public static IntPtr Find(int pid,string title){
  IntPtr found=IntPtr.Zero; EnumWindows(delegate(IntPtr h,IntPtr l){
   uint p;GetWindowThreadProcessId(h,out p);
   if(p==pid){var b=new StringBuilder(256);GetWindowText(h,b,b.Capacity);if(b.ToString()==title){found=h;return false;}}
   return true;
  },IntPtr.Zero);return found;
 }
 public static string Monitor(IntPtr h){Mon m=new Mon();m.size=Marshal.SizeOf(typeof(Mon));if(!GetMonitorInfo(MonitorFromWindow(h,2),ref m))throw new Exception("Monitor");return m.device;}
 public static Rect Bounds(IntPtr h){Rect r;if(!GetWindowRect(h,out r))throw new Exception("RECT");return r;}
}
"@
