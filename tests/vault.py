"""Exercise sidecar recognition with a temporary library and no media servers."""
from pathlib import Path
import sys
import tempfile
import xml.etree.ElementTree as ET
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "deploy"))
from vault_index import catalog

with tempfile.TemporaryDirectory() as temp:
    root = Path(temp)
    (root / "Example abc_001.mp4").write_bytes(b"demo")
    (root / "Other.mp4").write_bytes(b"demo")
    (root / "Test-002.mp4").symlink_to(root / "Other.mp4")
    (root / "Test-003.mp4").write_bytes(b"demo")
    (root / "Test-003.nfo").write_text("original")
    assert catalog(root) == 1
    assert catalog(root, True, ["sample & test", "中文"], "个人") == 1
    doc = ET.parse(root / "Example abc_001.nfo")
    assert doc.findtext("title") == "ABC-001 Example"
    assert doc.findtext("genre") == "个人"
    assert [v.text for v in doc.findall("tag")] == ["sample & test", "中文"]
    assert (root / "Test-003.nfo").read_text() == "original"
    assert catalog(root, True) == 0
print("Isolated index checks passed")
