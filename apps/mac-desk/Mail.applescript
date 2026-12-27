-- Only the owner can send the visible message from Mail.
on performrequest(taskName, firstValue, secondValue, thirdValue)
  with timeout of 12 seconds
    tell application "/System/Applications/Mail.app"
      if taskName is "check_access" then
        get version
        return {{"ok"}}
      end if
      if taskName is "open_mail_draft" then
        set draftMessage to make new outgoing message with properties {visible:false, subject:secondValue, content:thirdValue}
        tell draftMessage to make new to recipient at end of to recipients with properties {address:firstValue}
        set visible of draftMessage to true
        activate
        return {{"opened"}}
      else if taskName is "read_mail" then
        set targetID to firstValue as integer
        set candidate to first message of inbox whose id is targetID
        if (subject of candidate as string) is not secondValue then error "Subject changed"
        if (sender of candidate as string) is not thirdValue then error "Sender changed"
        return {{id of candidate as string, subject of candidate as string, sender of candidate as string, content of candidate as string}}
      else if taskName is "search_mail" then
        set rowCount to count of messages of inbox
        if rowCount > 100 then set rowCount to 100
        if rowCount is 0 then return {}
        set subjects to subject of messages 1 thru rowCount of inbox
        set senders to sender of messages 1 thru rowCount of inbox
        set results to {}
        repeat with i from 1 to rowCount
          if ((item i of subjects as string) contains firstValue) or ((item i of senders as string) contains firstValue) then
            set candidate to message i of inbox
            set end of results to {id of candidate as string, subject of candidate as string, sender of candidate as string}
            if (count results) ≥ 10 then exit repeat
          end if
        end repeat
        return results
      end if
    end tell
  end timeout
  error "Unknown action"
end performrequest
