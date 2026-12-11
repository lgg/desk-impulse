use crate::{win,bridge};
use desk_impulse_core::{*,engine::{Platform,Control},geometry::{self,Rect}};
use anyhow::{anyhow,bail,ensure,Result};
use std::{collections::BTreeMap,path::Path,process::Command,time::Duration};

#[derive(Default)]pub struct Windows { undo:Vec<Window> }
fn interrupted(c:&Control<'_>)->Result<()> {c.check().map_err(|s|anyhow!("{s:?}"))}
fn named(id:&str)->Result<Display>{
    let mut ds=win::displays().into_iter().filter(|d|d.id==id);
    let d=ds.next().ok_or_else(||anyhow!("Target display is disconnected"))?;ensure!(ds.next().is_none(),"Display identity is ambiguous");Ok(d)
}
fn target(t:&DisplayTarget,ctx:&InvocationContext,w:Option<&Window>)->Result<Display>{
    match t {
        DisplayTarget::Named(id)=>named(id),
        DisplayTarget::Cursor=>named(&ctx.cursor_display.as_ref().ok_or_else(||anyhow!("Cursor display missing"))?.id),
        DisplayTarget::Foreground=>named(&ctx.foreground_display.as_ref().ok_or_else(||anyhow!("Foreground display missing"))?.id),
        DisplayTarget::Existing=>named(&w.ok_or_else(||anyhow!("Existing window required"))?.display),
        DisplayTarget::Primary=>win::displays().into_iter().find(|d|d.primary).ok_or_else(||anyhow!("Primary display missing"))
    }
}
fn selected(t:&WindowTarget,ctx:&InvocationContext,outputs:&BTreeMap<String,Output>)->Result<Window>{
    if let WindowTarget::Durable{executable,title,elevated}=t{
        let mut matches=win::windows().into_iter().filter(|w|!executable.is_empty()&&w.executable.eq_ignore_ascii_case(executable)&&w.title==*title&&w.elevated==*elevated);
        let w=matches.next().ok_or_else(||anyhow!("Durable window match missing"))?;ensure!(matches.next().is_none(),"Durable window match ambiguous");return Ok(w)
    }
    let id=match t{WindowTarget::Durable{..}=>None,WindowTarget::Foreground=>ctx.foreground.as_ref(),WindowTarget::Exact(id)=>Some(id),WindowTarget::Output(id)=>match outputs.get(id){Some(Output::Window(w))=>Some(w),_=>None}}.ok_or_else(||anyhow!("Window target missing"))?;
    win::windows().into_iter().find(|w|&w.id==id).ok_or_else(||anyhow!("Window closed, inaccessible or changed"))
}
fn basename(s:&str)->String{Path::new(s).file_name().unwrap_or_default().to_string_lossy().to_lowercase()}
fn matches(w:&Window,exe:&str,elevated:bool)->bool{
    let candidate=basename(&w.executable);let wanted=basename(exe);
    w.elevated==Some(elevated)&&(candidate==wanted||(!wanted.contains('.')&&candidate==format!("{wanted}.exe"))||(wanted=="wt.exe"&&candidate=="windowsterminal.exe"))
}
fn move_near(w:&Window,p:&Placement,ctx:&InvocationContext)->Result<()>{
    let d=target(&p.display,ctx,Some(w))?;
    let size=p.size.unwrap_or([w.rect.w,w.rect.h]);
    win::place(&w.id,geometry::near_cursor(d.work,ctx.cursor,size,p.center))
}
fn launch(exe:&str,args:&[String],cwd:&str,elevated:bool)->Result<Launched>{
    if elevated {let p=win::shell(exe,args,cwd,true)?.ok_or_else(||anyhow!("Elevated launch has no observable process"))?;return Ok(Launched::Shell(p))}
    let mut cmd=Command::new(exe);cmd.args(args);if !cwd.is_empty(){cmd.current_dir(cwd);}
    Ok(Launched::Child(cmd.spawn()?))
}
enum Launched{Child(std::process::Child),Shell(win::Owned)}
impl Launched{
    fn pid(&self)->u32{match self{Self::Child(p)=>p.id(),Self::Shell(p)=>win::pid(p)}}
    fn exit(&mut self)->Result<Option<i32>>{match self{Self::Child(p)=>Ok(p.try_wait()?.map(|s|s.code().unwrap_or(-1))),Self::Shell(p)=>win::exit_code(p)}}
}
fn correlate(before:&[Window],p:&Launched,exe:&str,elevated:bool,c:&Control<'_>)->Result<Window>{
    // Require a new live window belonging to the actual spawned process; never move an unrelated existing window.
    let deadline=std::time::Instant::now()+Duration::from_secs(12);
    while std::time::Instant::now()<deadline{
        interrupted(c)?;
        let mut candidates=win::windows().into_iter().filter(|w|w.id.pid==p.pid()&&matches(w,exe,elevated)&&!before.iter().any(|b|b.id==w.id));
        if let Some(w)=candidates.next(){ensure!(candidates.next().is_none(),"Multiple new windows; cannot identify target");return Ok(w)}
        std::thread::sleep(Duration::from_millis(80));
    }bail!("No unambiguous new window from launched process")
}
impl Windows {
    fn apply(&mut self,moves:Vec<(Window,Rect)>,preserve:bool,c:&Control<'_>)->Outcome{
        if moves.is_empty(){return Outcome::new(Status::Failed,"No eligible windows")}
        self.undo=moves.iter().map(|(w,_)|w.clone()).collect();let(mut ok,mut fail)=(0,0);
        for (w,r) in &moves{
            if let Err(status)=c.check(){return Outcome::new(status,format!("Interrupted after {ok} moves; undo is available"))}
            if win::place(&w.id,*r).is_ok(){ok+=1;if preserve{win::restore_state(w);}}else{fail+=1;}
        }
        Outcome::new(if fail==0{Status::Success}else if ok>0{Status::Partial}else{Status::Failed},format!("{ok} moved, {fail} failed")).with_output(Output::Windows(moves.into_iter().map(|(w,_)|w.id).collect()))
    }
    fn perform(&mut self,a:&Action,s:&Settings,ctx:&InvocationContext,o:&BTreeMap<String,Output>,c:&Control<'_>)->Result<Outcome>{
        interrupted(c)?;
        match a{
            Action::CopySnippet{snippet}=>{
                let text=&s.snippets.iter().find(|s|&s.id==snippet).ok_or_else(||anyhow!("Snippet missing"))?.text;
                win::clipboard(text,c)?;Ok(Outcome::success("Snippet copied"))
            },
            Action::Focus{window,toggle,placement}=>{
                let w=selected(window,ctx,o)?;win::focus(&w.id,*toggle)?;
                if let Some(p)=placement{if p.move_existing{move_near(&w,p,ctx)?;}}
                Ok(Outcome::success("Window action completed").with_output(Output::Window(w.id)))
            },
            Action::Launch{executable,args,cwd,mode,elevated,placement}=>{
                let before=win::windows();
                if *mode!=LaunchMode::AlwaysNew{
                    let mru=win::recent();
                    let found=mru.iter().chain(before.iter()).find(|w|matches(w,executable,*elevated));
                    if let Some(w)=found{
                        win::focus(&w.id,*mode==LaunchMode::Toggle)?;
                        if let Some(p)=placement{if p.move_existing{move_near(w,p,ctx)?;}}
                        return Ok(Outcome::success("Existing window selected").with_output(Output::Window(w.id.clone())))
                    }
                    ensure!(*mode!=LaunchMode::FocusOnly,"No matching application window");
                }
                let p=launch(executable,args,cwd,*elevated)?;
                let w=correlate(&before,&p,executable,*elevated,c)?;
                if let Some(p)=placement{move_near(&w,p,ctx)?;}
                win::focus(&w.id,false)?;
                Ok(Outcome::success("New application window verified").with_output(Output::Window(w.id)))
            },
            Action::Command{executable,args,cwd,elevated}=>{
                let mut p=launch(executable,args,cwd,*elevated)?;
                loop{interrupted(c)?;if let Some(code)=p.exit()?{return Ok(Outcome::new(if code==0{Status::Success}else{Status::Failed},format!("Process exit code: {code}")).with_output(Output::ExitCode(code)))}std::thread::sleep(Duration::from_millis(40));}
            },
            Action::Browser{url,profile,mode,fallback,system,selected,placement}=>{
                if *system{ensure!(*mode==BrowserMode::NewTab&&selected.is_none()&&profile.is_none()&&placement.is_none(),"Default handler only supports basic URL opening");win::shell(url,&[],"",false)?;return Ok(Outcome::success("URL handed to the system handler"))}
                let before=win::windows();
                let out=bridge::action(url,profile.as_deref(),mode,fallback,selected.as_ref(),c)?;
                if let Some(p)=placement{
                    let end=std::time::Instant::now()+Duration::from_secs(3);
                    while std::time::Instant::now()<end{
                        interrupted(c)?;
                        let fg=unsafe{win::GetForegroundWindow()} as u64;
                        let mut candidates=win::windows().into_iter().filter(|w|basename(&w.executable)=="chrome.exe"&&!before.iter().any(|b|b.id==w.id));
                        if let Some(w)=candidates.next(){if candidates.next().is_none()&&w.id.handle==fg{
                            return Ok(match move_near(&w,p,ctx){Ok(())=>Outcome::success("Browser tab and new native window verified").with_output(Output::Tab(out)),Err(_)=>Outcome::new(Status::Partial,"Browser tab opened, window placement failed").with_output(Output::Tab(out))});
                        }}
                        std::thread::sleep(Duration::from_millis(80));
                    }
                    if p.move_existing || *mode==BrowserMode::NewWindow{return Ok(Outcome::new(Status::Partial,"Browser action completed; native window identity could not be verified").with_output(Output::Tab(out)))}
                }
                Ok(Outcome::success("Browser tab operation completed").with_output(Output::Tab(out)))
            },
            Action::Arrange{selection,display,layout,gap,padding}=>{
                let d=target(display,ctx,None)?;let all=if selection.rule==Selection::Recent{win::recent()}else{win::windows()};
                let ws=geometry::select(&all,selection,if selection.rule==Selection::Visible{Some(d.id.as_str())}else{None});
                let cells=geometry::cells(d.work,layout,ws.len(),*gap,*padding)?;
                Ok(self.apply(ws.into_iter().zip(cells).collect(),false,c))
            },
            Action::Transfer{window,display,group,include_minimized}=>{
                let w=selected(window,ctx,o)?;let src=named(&w.display)?;let dst=named(display)?;ensure!(src.id!=dst.id,"Window already on target display");
                let ws=if *group{win::windows().into_iter().filter(|x|x.display==src.id&&(*include_minimized||!x.minimized)).collect()}else{vec![w]};
                Ok(self.apply(ws.into_iter().map(|w|{let r=geometry::transfer(w.rect,src.work,dst.work);(w,r)}).collect(),true,c))
            },
            Action::Swap{first,second,include_minimized}=>{
                let a=named(first)?;let b=named(second)?;ensure!(a.id!=b.id,"Select two distinct displays");
                let snapshot=win::windows();let moves=snapshot.into_iter().filter(|w|*include_minimized||!w.minimized).filter_map(|w|{
                    let r=if w.display==a.id{geometry::transfer(w.rect,a.work,b.work)}else if w.display==b.id{geometry::transfer(w.rect,b.work,a.work)}else{return None};Some((w,r))
                }).collect();Ok(self.apply(moves,true,c))
            },
            Action::Undo=>{
                ensure!(!self.undo.is_empty(),"No layout operation to undo");
                let(mut ok,mut failed)=(0,Vec::new());
                for w in self.undo.drain(..){if c.check().is_err()||named(&w.display).is_err()||win::place(&w.id,w.rect).is_err(){failed.push(w)}else{win::restore_state(&w);ok+=1;}}
                self.undo=failed;Ok(Outcome::new(if self.undo.is_empty(){Status::Success}else if ok>0{Status::Partial}else{Status::Failed},format!("{ok} restored; {} remaining",self.undo.len())))
            },Action::Workflow{..}=>bail!("Workflow must run through action engine")
        }
    }
}
impl Platform for Windows{
    fn snapshot(&self,source:&str)->InvocationContext{win::snapshot(source)}
    fn windows(&self,recent:bool)->Vec<Window>{if recent{win::recent()}else{win::windows()}}
    fn displays(&self)->Vec<Display>{win::displays()}
    fn condition(&mut self,condition:&Condition,ctx:&InvocationContext,outputs:&BTreeMap<String,Output>,c:&Control<'_>)->Result<bool>{
        interrupted(c)?;
        match condition{Condition::WindowExists(t)=>Ok(selected(t,ctx,outputs).is_ok()),Condition::DisplayExists(id)=>Ok(named(id).is_ok()),Condition::UrlExists(url)=>Ok(bridge::tabs(c)?.iter().any(|t|exact_url(&t.url,url))),_=>Ok(true)}
    }
    fn execute(&mut self,action:&Action,settings:&Settings,ctx:&InvocationContext,outputs:&BTreeMap<String,Output>,control:&Control<'_>)->Outcome{
        match self.perform(action,settings,ctx,outputs,control){Ok(o)=>o,Err(e)=>Outcome::new(control.check().err().unwrap_or(Status::Failed),e.to_string())}
    }
}
