"""Print artifacts of a finished Chiplab job: python harness/fetch_job.py <job_id> <name>..."""
import os, sys
sys.path.insert(0, os.path.dirname(__file__))
from chiplab import Chiplab, load_env
from grade import download
load_env(os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), ".env")); lab = Chiplab()
for name in sys.argv[2:]:
    print("=====", name); print(download(lab, sys.argv[1], name)[:4000])
