-- All request text arrives as Apple event data. Never compile input as code.
on performrequest(taskName, firstValue, secondValue, thirdValue)
  with timeout of 12 seconds
    tell application "/System/Applications/Notes.app"
      if taskName is "check_access" then
        get version
        return {{"ok"}}
      end if
      if taskName is "add_note" then
        set destinationFolder to default folder of default account
        if (shared of destinationFolder) then error "Shared folder"
        make new note at destinationFolder with properties {body:firstValue}
        return {{"added"}}
      else if taskName is "read_note" then
        set candidate to note id firstValue
        if (shared of candidate) or (password protected of candidate) then error "Private note required"
        if (name of candidate as string) is not secondValue then error "Title changed"
        return {{id of candidate as string, name of candidate as string, plaintext of candidate as string}}
      else if taskName is "search_notes" then
        set rowCount to count of notes
        if rowCount > 100 then set rowCount to 100
        if rowCount is 0 then return {}
        set titles to name of notes 1 thru rowCount
        set results to {}
        repeat with i from 1 to rowCount
          if (item i of titles as string) contains firstValue then
            set candidate to note i
            if not ((shared of candidate) or (password protected of candidate)) then
              set end of results to {id of candidate as string, name of candidate as string}
              if (count results) ≥ 10 then exit repeat
            end if
          end if
        end repeat
        return results
      end if
    end tell
  end timeout
  error "Unknown action"
end performrequest
