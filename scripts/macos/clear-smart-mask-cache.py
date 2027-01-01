#!/usr/bin/env python3
"""Clear only the rebuildable NefKon CoreML compiled smart-mask cache."""
from pathlib import Path
import sys
sys.dont_write_bytecode = True
if sys.platform != "darwin":
    raise SystemExit("Run this command on macOS.")
sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "apps" / "desktop" / "src"))
from smart_mask_coreml_cache import clear, default_root
result = clear(default_root())
print({"cleared": "已清理智能蒙版编译缓存。", "absent": "未创建编译缓存。",
       "busy": "智能蒙版正在使用缓存，请关闭该任务或应用后重试。",
       "unavailable": "缓存目录状态异常或无权限，未删除。"}[result])
raise SystemExit(0 if result in ("cleared", "absent") else 1)
