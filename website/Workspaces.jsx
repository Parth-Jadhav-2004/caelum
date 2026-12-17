import {
  ArrowLeft,
  ArrowRight,
  Clock,
  Search,
  ChevronDown,
  Hash,
  Home,
  Bell,
  MoreHorizontal,
  Bookmark,
  MessagesSquare,
  Headphones,
  Star,
  Users,
  Plus,
  Bold,
  Italic,
  Link2,
  List,
  Code,
  Smile,
  AtSign,
  Send,
  FileText,
  Inbox,
  Settings,
  ChevronRight,
  PanelLeft,
  CalendarDays,
  CheckSquare,
  Folder,
  Lock,
  MessageSquare,
  Share,
  History,
  Paperclip,
} from "lucide-react";

function WorkspaceName() {
  return (
    <div className="workspaceName">
      <b>XYZ Studio</b>
      <ChevronDown />
    </div>
  );
}

function Message({ initials, name, time, children }) {
  return (
    <div className="chatMessage">
      <strong>{initials}</strong>
      <div>
        <b>{name}</b>
        <time>{time}</time>
        <div>{children}</div>
      </div>
    </div>
  );
}

export function Chat({ children }) {
  return (
    <div className="workspace chat">
      <div className="chatBar">
        <ArrowLeft />
        <ArrowRight />
        <Clock />
        <span>
          <Search /> Search XYZ Studio
        </span>
      </div>
      <div className="rail">
        <b>XYZ</b>
        <Home />
        Home
        <MessagesSquare />
        DMs
        <Bell />
        Activity
        <Bookmark />
        Later
        <MoreHorizontal />
        More
      </div>
      <div className="channelList">
        <WorkspaceName />
        <span>
          <MessagesSquare />
          Threads
        </span>
        <span>
          <Send />
          Drafts & sent
        </span>
        <span>
          <ChevronDown />
          Channels
        </span>
        {["general", "design", "launch", "research", "social"].map(
          (channel) => (
            <span
              key={channel}
              className={channel === "launch" ? "chosen" : ""}
            >
              <Hash />
              {channel}
            </span>
          ),
        )}
        <span>
          <ChevronDown />
          Direct messages
        </span>
        <span>
          <i />
          Maya Chen
        </span>
        <span>
          <i />
          Alex Park
        </span>
        <span>
          <i />
          Sam Rivera
        </span>
      </div>
      <div className="conversation">
        <div className="channelHeader">
          <Star />
          <b># launch</b>
          <Users /> 8 <Headphones />
          <MoreHorizontal />
        </div>
        <div className="day">
          <b>
            Today <ChevronDown />
          </b>
        </div>
        <Message initials="MC" name="Maya Chen" time="9:41 AM">
          The new landing page is ready for review. I’ve added the latest
          designs to the launch plan.
        </Message>
        <Message initials="AP" name="Alex Park" time="9:45 AM">
          Thanks, Maya! I’ll take a look before lunch.
        </Message>
        <Message initials="MC" name="Maya Chen" time="9:48 AM">
          Can someone walk Sam through the roadmap before our call tomorrow?
        </Message>
        <div className="composer">
          <div>
            <Bold />
            <Italic />
            <Link2 />
            <List />
            <Code />
          </div>
          {children}
          <div>
            <Plus />
            <Smile />
            <AtSign />
            <Paperclip />
            <Send />
          </div>
        </div>
      </div>
    </div>
  );
}

export function Notes({ children }) {
  return (
    <div className="workspace notes">
      <div className="pages">
        <WorkspaceName />
        <span>
          <Search />
          Search
        </span>
        <span>
          <Home />
          Home
        </span>
        <span>
          <Inbox />
          Inbox
        </span>
        <span>
          <Settings />
          Settings
        </span>
        <b>Workspace</b>
        <span>
          <Folder />
          Projects
        </span>
        <span className="chosen">
          <FileText />
          Launch notes
        </span>
        <span>
          <CheckSquare />
          Tasks
        </span>
        <span>
          <CalendarDays />
          Calendar
        </span>
        <b>Private</b>
        <span>
          <Lock />
          My notes
        </span>
        <span>
          <Plus />
          New page
        </span>
      </div>
      <div className="notePage">
        <div className="crumbs">
          <PanelLeft /> Projects <ChevronRight /> Launch notes <Share /> Share{" "}
          <MessageSquare />
          <History />
          <Star />
          <MoreHorizontal />
        </div>
        <div className="paper">
          <FileText />
          <strong>Launch notes</strong>
          <b>Design review</b>
          <div>
            We’re ready to share the new homepage. Let’s give everyone time to
            review it before the launch.
          </div>
          <b>Next steps</b>
          <div>
            <CheckSquare /> Send the preview link to the team.
          </div>
          {children}
        </div>
      </div>
    </div>
  );
}
