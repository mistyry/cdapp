import os
import re
import shutil
import subprocess
import tempfile
from pathlib import Path

root = Path(__file__).resolve().parent
compiler = os.environ.get("CXX") or shutil.which("clang++") or shutil.which("cl")
if not compiler:
    raise SystemExit("需要 C++ 编译器")

common = r'''using int32_t = int;
extern "C" int printf(const char*, ...);
constexpr int SHARE_OK=0, SHARE_ERR_NOT_STARTED=-1, SHARE_ERR_STATE=-6, SHARE_ERR_PUBLISH=-13, SHARE_WEV_PAUSED=7;
int notices=0;
void oemit(int,int){notices++;}
#define CHECK(x) do { if(!(x)){printf("failed line %d\n",__LINE__);return 1;} } while(0)
'''
volc = r'''constexpr const char* kMuteVideo="mute-video";
constexpr const char* kUnmuteVideo="unmute-video";
int result=-123, unpublishes=0, publishes=0, messages=0;
struct Room {
 void sendRoomMessage(const char*){messages++;}
 int unpublishScreen(int){unpublishes++;return result;}
 int publishScreen(int){publishes++;return result;}
} room;
Room* g_room=&room;
bool g_paused=false,g_published=true;
int g_media=2;
template<class F> bool on_sdk(F& f){f();return true;}
'''
volc_test = r'''int main(){
 int sdk=0;
 CHECK(volc_pause(1,&sdk)==SHARE_ERR_PUBLISH && sdk==-123);
 CHECK(!g_paused && g_published && notices==0 && messages==0);
 result=0;
 CHECK(volc_pause(1,&sdk)==0 && g_paused && !g_published);
 CHECK(unpublishes==2 && notices==1 && messages==1);
 result=-456;
 CHECK(volc_pause(0,&sdk)==SHARE_ERR_PUBLISH && sdk==-456);
 CHECK(g_paused && !g_published && notices==1);
 result=0;
 CHECK(volc_pause(0,&sdk)==0 && !g_paused && g_published);
 CHECK(publishes==2 && notices==2 && messages==2);
 printf("Volc pause failure and retry passed\n");
}
'''
agora = r'''int g_lock=0,video_result=-123,audio_result=0,video_calls=0,audio_calls=0;
void AcquireSRWLockExclusive(int*){}
void ReleaseSRWLockExclusive(int*){}
int video_script[8]={},video_count=0,video_pos=0;
struct Engine {
 int muteLocalVideoStream(bool){video_calls++;return video_pos<video_count?video_script[video_pos++]:video_result;}
 int muteLocalAudioStream(bool){audio_calls++;return audio_result;}
} engine;
Engine* g_engine=&engine;
bool g_paused=false,g_pushing=true,g_own=true,g_pause_dirty=false;
'''
agora_test = r'''int main(){
 int sdk=0;
 CHECK(agora_pause(1,&sdk)==SHARE_ERR_PUBLISH && sdk==-123);
 CHECK(!g_paused && notices==0 && audio_calls==0);
 video_result=0;audio_result=-456;
 CHECK(agora_pause(1,&sdk)==SHARE_ERR_PUBLISH && sdk==-456);
 CHECK(!g_paused && notices==0 && video_calls==3);
 audio_result=0;
 CHECK(agora_pause(1,&sdk)==0 && g_paused && notices==1);
 audio_result=-789;
 CHECK(agora_pause(0,&sdk)==SHARE_ERR_PUBLISH && sdk==-789);
 CHECK(g_paused && notices==1);
 audio_result=0;
 CHECK(agora_pause(0,&sdk)==0 && !g_paused && notices==2);
 notices=0;
 video_script[0]=0;video_script[1]=-999;video_script[2]=0;video_count=3;video_pos=0;
 audio_result=-456;
 CHECK(agora_pause(1,&sdk)==SHARE_ERR_PUBLISH && sdk==-999);
 CHECK(!g_paused && g_pause_dirty && notices==0);
 audio_result=0;
 CHECK(agora_pause(0,&sdk)==0 && !g_paused && !g_pause_dirty);
 CHECK(video_pos==3 && notices==1);
 printf("Agora video/audio and rollback failure retries passed\n");
}
'''

with tempfile.TemporaryDirectory(prefix="cdapp-native-pause-") as directory:
    output = Path(directory).resolve()
    for name, prelude, body, following in [
        ("volc", volc, volc_test, "volc_encoder"),
        ("agora", agora, agora_test, "agora_own_start"),
    ]:
        text = (root / f"{name}_bridge.cpp").read_text(encoding="utf-8")
        function = re.search(rf'extern "C" int32_t {name}_pause\(.*?(?=extern "C" int32_t {following})', text, re.S)
        if function is None:
            raise SystemExit("未找到暂停函数")
        source = output / f"{name}.cpp"
        executable = output / f"{name}.exe"
        source.write_text(common + prelude + function.group() + body, encoding="utf-8")
        flags = ["/nologo", "/EHsc", str(source), f"/Fe:{executable}"] if Path(compiler).stem == "cl" else ["-std=c++17", str(source), "-o", str(executable)]
        subprocess.run([compiler, *flags], cwd=output, check=True)
        subprocess.run([str(executable)], check=True)
