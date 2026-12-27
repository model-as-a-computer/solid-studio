use std::{env,fs,process::{Command,Stdio},time::Duration,thread::sleep,io::{self,BufRead,Write}};
use makepad_remote::{Client,app};
fn main(){
 let root=env::var("REV").unwrap();
 let mut studio=None;
 let mut client: Option<Client>=None;
 println!("READY");
 for line in io::stdin().lock().lines(){
    let cmd=line.unwrap();
    if cmd.starts_with("start "){
        if let Some(ref c)=client { c.close(); } client=None;
        let log=fs::File::create(format!("{root}/logs/{}.log",&cmd.split_whitespace().nth(1).unwrap())).unwrap();
        let path=format!("{root}/app");
        let child=Command::new(format!("{path}/bin/solid-studio")).current_dir(&path)
            .env("PATH","/usr/bin:/bin:/usr/sbin:/sbin").arg("--remote").args(cmd.split_whitespace().skip(2))
            .stdout(Stdio::from(log.try_clone().unwrap())).stderr(Stdio::from(log)).stdin(Stdio::null())
            .spawn().expect("launch");
        println!("STARTED {}",child.id());
        studio=Some(child);
    } else if cmd=="connect"{
        let pid=studio.as_ref().unwrap().id().to_string();
        match Client::connect(&pid){
           Ok(c)=>{c.set_timeout(Some(Duration::from_secs(25)));client=Some(c);println!("CONNECTED {}", pid);},
           Err(e)=>println!("ERROR {e:?}"),
        }
    } else if cmd=="stop" || cmd=="exit" {
        if let Some(c)=client.take(){let _=app::run_line(&c,"quit",&mut |_|true);c.close();}
        if let Some(mut child)=studio.take(){
            for _ in 0..40 { if child.try_wait().unwrap().is_some(){break;} sleep(Duration::from_millis(50));}
            if child.try_wait().unwrap().is_none(){ let _=child.kill(); }
            println!("STOPPED {:?}",child.wait());
        }
        if cmd=="exit"{break;}
    } else if let Some(ms)=cmd.strip_prefix("sleep "){
        sleep(Duration::from_millis(ms.parse().unwrap()));
    } else if let Some(ref c)=client{
        match app::run_line(c,&cmd,&mut |s|{println!("{}",s);true}){
          Ok(false)=>(),other=>println!("RESULT {other:?}"),
        }
    } else {println!("NO CONNECTION");}
    println!("DONE");
    io::stdout().flush().unwrap();
 }
 if let Some(mut c)=studio{let _=c.kill();let _=c.wait();}
}
